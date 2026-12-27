#!/usr/bin/env python3
"""Curate and verify Rastra catalog/v1/index.json and catalog/v2/ exclusively from catalog/approved.json.

Usage (run via office-py for --refresh / --v2 builds, which provide Pillow + NumPy;
plain python3 works for offline --verify and --v2 --verify):
    office-py scripts/curate-catalog.py --refresh
    office-py scripts/curate-catalog.py --v2
    python3   scripts/curate-catalog.py --verify
    python3   scripts/curate-catalog.py --v2 --verify

Design invariants (ADR-0011):
- Zero bulk scraping: BOTH catalog/v1/index.json and catalog/v2/ are built EXCLUSIVELY from
  the hand-vetted catalog/approved.json allowlist.
- `--verify` and `--v2 --verify` reject any entry whose (id, master_url, thumb_url) is not
  present in catalog/approved.json.
- Strict open-license whitelist (CC0-1.0, CC-BY-4.0, Public Domain, US-PD); zero Pexels,
  Unsplash, Pixabay, Wallhaven, CC-BY-SA, CC-BY-NC, CC-BY-ND, or museum-scan entries.
- 100% live HTTP 200 reachability (redirects disabled / SSRF guard), distinct master != thumb,
  real full-pixel PIL decode, exact streamed SHA-256, dHash Hamming dedup (> 6), and canonical
  digest signatures matching crates/bp-catalog bit-for-bit.
- Deep-space entries (Orbital 8K / NASA / ESA Hubble) allow dark cosmic luma >= 0.008.
"""

from __future__ import annotations

import argparse
import base64
import concurrent.futures as cf
import hashlib
import html
import io
import json
import os
import re
import shutil
import struct
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

try:
    import numpy as np
    from PIL import Image, ImageDraw, UnidentifiedImageError
except Exception:  # Offline `--verify` works without Pillow/NumPy installed.
    np = None  # type: ignore[assignment]
    Image = None  # type: ignore[assignment]
    ImageDraw = None  # type: ignore[assignment]
    UnidentifiedImageError = Exception  # type: ignore[assignment,misc]

if Image is not None:
    Image.MAX_IMAGE_PIXELS = 120_000_000


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    """Refuse every HTTP redirect so allowlisted hosts can never be bypassed (SSRF guard)."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):  # noqa: D401
        raise urllib.error.HTTPError(
            req.full_url, code, f"redirect blocked to {newurl}", headers, fp
        )


_OPENER = urllib.request.build_opener(_NoRedirect())


def http_open(req: urllib.request.Request, timeout: int):
    """Open an HTTPS request with redirects disabled (strict host allowlist boundary)."""
    return _OPENER.open(req, timeout=timeout)


REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_APPROVED_PATH = REPO_ROOT / "catalog" / "approved.json"
DEFAULT_INDEX_PATH = REPO_ROOT / "catalog" / "v1" / "index.json"
V2_DEFAULT_DIR = REPO_ROOT / "catalog" / "v2"

APPROVED_SCHEMA = "rastra.catalog.approved.v1"

# ---- Catalog v1 constants ----
SCHEMA = "rastra.catalog.v1"
REVISION = 2
DEFAULT_GENERATED_AT = "2026-12-27T00:00:00Z"
SIGNATURE_ALG = "sha256-digest"
SIGNATURE_KEY_ID = "catalog-v1"

MIN_TOTAL_ENTRIES = 40
MIN_PER_ACTIVE_COLLECTION = 10
MAX_INDEX_BYTES = 100 * 1024  # 100 KB ceiling
MAX_MASTER_BYTES = 32 * 1024 * 1024  # 32 MiB cap per image master
MAX_LQIP_B64_LEN = 512
MIN_WIDTH = 3840
MIN_HEIGHT = 2160
DEDUP_MAX_HAMMING = 6
MIN_LUMA_SPACE = 0.008
MIN_LUMA_LANDSCAPE = 0.015
MAX_LUMA = 0.78

COLLECTIONS = (
    "Swiss Concrete",
    "Alpine Mist",
    "Orbital 8K",
    "Kinetic Silk",
    "Museum CC0",
)
ACTIVE_COLLECTIONS = (
    "Orbital 8K",
    "Alpine Mist",
    "Kinetic Silk",
    "Swiss Concrete",
)

ALLOWED_LICENSES = frozenset(
    {
        "Public Domain",
        "US-PD",
        "CC0-1.0",
        "CC-BY-4.0",
    }
)
ALLOWED_KINDS = frozenset({"image", "video", "shader"})
ALLOWED_FX = frozenset(
    {
        "none",
        "ascii",
        "halftone",
        "dither",
        "crt",
        "grain",
        "chromatic",
        "bloom",
        "braille",
    }
)
FORBIDDEN_SUBSTRINGS = ("pexels", "unsplash", "pixabay", "wallhaven")

ENTRY_KEYS = (
    "id",
    "title",
    "source",
    "collection",
    "kind",
    "master_url",
    "thumb_480_url",
    "lqip_b64",
    "sha256",
    "dhash64",
    "width",
    "height",
    "luma",
    "license",
    "attribution",
    "default_fx",
)

ID_RE = re.compile(r"^[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$")
HEX64_RE = re.compile(r"^[0-9a-f]{64}$")
HEX16_RE = re.compile(r"^[0-9a-f]{16}$")
TAG_RE = re.compile(r"<[^>]+>")
WS_RE = re.compile(r"\s+")
BUILTIN_ID_RE = re.compile(r"^builtin://[A-Za-z0-9_-]{1,96}$")

HTTP_HEADERS = {
    "User-Agent": "RastraCatalog/2.1 (+https://github.com/azixxxxx/rastra)",
    "Accept": "*/*",
}
WM_HEADERS = {
    "User-Agent": "RastraCatalog/2.1 (https://github.com/azixxxxx/rastra)",
    "Accept": "*/*",
}

CATALOG_HOSTS = frozenset(
    {
        "images-assets.nasa.gov",
        "svs.gsfc.nasa.gov",
        "cdn.esahubble.org",
        "esahubble.org",
        "stsci-opo.org",
        "webbtelescope.org",
        "science.nasa.gov",
        "upload.wikimedia.org",
        "thumb.wikimedia.org",
        "commons.wikimedia.org",
        "images.metmuseum.org",
        "images2.metmuseum.org",
        "www.artic.edu",
        "artic.edu",
        "openaccess-cdn.clevelandart.org",
        "api.nga.gov",
        "iip.smk.dk",
        "iiif.wellcomecollection.org",
    }
)

# ---- Catalog v2 constants (ADR-0009, ADR-0011) ----
V2_SCHEMA = "rastra.catalog.v2"
V2_REVISION = 2
V2_SIGNATURE_KEY_ID = "catalog-v2"
V2_MAX_ENTRIES = 10_000
V2_MAX_INDEX_LZ4_BYTES = 2 * 1024 * 1024
V2_MAX_INDEX_RAW_BYTES = 8 * 1024 * 1024
V2_MAX_DETAILS_LZ4_BYTES = 4 * 1024 * 1024
V2_MAX_DETAILS_RAW_BYTES = 8 * 1024 * 1024
V2_MAX_MANIFEST_BYTES = 256 * 1024
V2_SHARD_COUNT = 4
V2_MIN_WIDTH = 1920
V2_MIN_HEIGHT = 1080
V2_MAX_DIM = 32768
V2_MASTER_MAX_BYTES = 32 * 1024 * 1024
V2_THUMB_MAX_BYTES = 4 * 1024 * 1024
V2_DEDUP_MAX_HAMMING = 6
V2_MIN_ENTRIES = 40
V2_TARGET_ENTRIES = 80
V2_INDEX_MAGIC = b"RSTRC2IX"
V2_DETAILS_MAGIC = b"RSTRC2DT"
V2_INDEX_HEADER_SIZE = 32
V2_INDEX_RECORD_SIZE = 42
V2_DETAILS_HEADER_SIZE = 32
V2_DETAILS_RECORD_SIZE = 68
V2_MAX_TAGS_PER_ENTRY = 4

V2_SOURCES = (
    "Wikimedia Commons",
    "ESA/Hubble",
    "NASA Image and Video Library",
)

V2_LICENSE_URLS = {
    "CC0-1.0": "https://creativecommons.org/publicdomain/zero/1.0/",
    "Public Domain": "https://creativecommons.org/publicdomain/mark/1.0/",
    "CC-BY-4.0": "https://creativecommons.org/licenses/by/4.0/",
    "US-PD": "https://www.nasa.gov/nasa-brand-center/images-and-media/",
}

V2_FX_CYCLE = (
    "none",
    "ascii",
    "halftone",
    "dither",
    "crt",
    "grain",
    "chromatic",
    "bloom",
    "braille",
)
V2_ASPECT_NAMES = {0: "16:9", 1: "16:10", 2: "21:9", 3: "other"}

MUSEUM_JUNK_RE = re.compile(
    r"\b(wellcome|cleveland museum|national gallery of art|statens museum|"
    r"art institute of chicago|metropolitan museum|the met open access)\b",
    re.I,
)


# ---- Shared helpers ----


def clean_text(raw: Any, max_len: int = 160) -> str:
    if raw is None:
        return ""
    text = html.unescape(TAG_RE.sub(" ", str(raw)))
    text = "".join(ch if ord(ch) >= 0x20 else " " for ch in text)
    text = WS_RE.sub(" ", text).strip()
    if len(text) > max_len:
        text = text[: max_len - 3].rstrip() + "..."
    return text


def v2_truncate_bytes(text: str, max_bytes: int) -> str:
    encoded = text.encode("utf-8")
    if len(encoded) <= max_bytes:
        return text
    cut = encoded[: max_bytes - 3].decode("utf-8", errors="ignore").rstrip()
    return cut + "..."


def v2_clean(raw: Any, max_len: int = 160) -> str:
    return v2_truncate_bytes(clean_text(raw, max_len), max_len)


def contains_forbidden(text: str) -> str | None:
    low = text.lower()
    for bad in FORBIDDEN_SUBSTRINGS:
        if bad in low:
            return bad
    return None


def _strict_https_host(url: str) -> str | None:
    """Mirror Rust `crate::url::parse_https`: strict https host extraction with traversal guard."""
    if not isinstance(url, str) or not url or len(url) > 2048:
        return None
    if any(ord(c) < 0x20 or ord(c) == 0x7F or c in ' \\"<>' for c in url):
        return None
    if not url.startswith("https://"):
        return None
    rest = url[len("https://") :]
    end = len(rest)
    for ch in ("/", "?", "#"):
        pos = rest.find(ch)
        if pos != -1 and pos < end:
            end = pos
    authority = rest[:end]
    if not authority or "@" in authority or authority.count(":") > 1:
        return None
    if ":" in authority:
        host, port = authority.split(":", 1)
        if port != "443":
            return None
    else:
        host = authority
    if not host or not all(c.isalnum() or c in ".-" for c in host):
        return None
    if host.startswith(".") or host.endswith(".") or ".." in host:
        return None
    for label in host.split("."):
        if not label or label.isdigit() or label.lower().startswith("0x"):
            return None
    tail = rest[end:]
    path_end = len(tail)
    for ch in ("?", "#"):
        pos = tail.find(ch)
        if pos != -1 and pos < path_end:
            path_end = pos
    path = tail[:path_end]
    if "%2e" in path.lower():
        return None
    for seg in path.split("/"):
        if seg in (".", "..") or "\\" in seg:
            return None
    return host.lower()


def catalog_url_host_ok(url: str, allow_builtin: bool = False) -> bool:
    if allow_builtin and isinstance(url, str) and BUILTIN_ID_RE.match(url):
        return True
    host = _strict_https_host(url)
    return host is not None and host in CATALOG_HOSTS


def clean_field_ok(value: Any, max_len: int, allow_empty: bool = False) -> bool:
    if not isinstance(value, str):
        return False
    if not allow_empty and not value.strip():
        return False
    if len(value.encode("utf-8")) > max_len:
        return False
    return not any(ord(c) < 0x20 or ord(c) == 0x7F for c in value)


def v2_aspect_code(w: int, h: int) -> int | None:
    """Exact integer aspect bucket matching crates/bp-catalog/src/index_v2.rs."""
    if not w or not h or w <= h or (w / h) < 1.3:
        return None
    if abs(9 * w - 16 * h) * 100 <= 16 * h:
        return 0
    if abs(10 * w - 16 * h) * 100 <= 16 * h:
        return 1
    if abs(1000 * w - 2370 * h) * 100 <= 2370 * h * 3:
        return 2
    return 3


def v2_resolution_tier(w: int, h: int) -> str | None:
    if w >= 3840 and h >= 2160:
        return "4K+"
    if w >= 2560 and h >= 1440:
        return "2K+"
    if w >= 1920 and h >= 1080:
        return "1080p+"
    return None


def hamming_distance(hex_a: str, hex_b: str) -> int:
    return bin(int(hex_a, 16) ^ int(hex_b, 16)).count("1")


def v2_hamming(a: int, b: int) -> int:
    return bin(a ^ b).count("1")


# ---- Hand-vetted allowlist loader (`catalog/approved.json`) ----


def load_approved_allowlist(path: Path = DEFAULT_APPROVED_PATH) -> tuple[list[dict[str, Any]], dict[str, dict[str, Any]]]:
    """Load and structurally validate `catalog/approved.json`. Fail closed on any policy violation."""
    if not path.exists():
        raise RuntimeError(f"missing hand-vetted allowlist: {path}")
    raw = path.read_text(encoding="utf-8")
    for bad in FORBIDDEN_SUBSTRINGS:
        if bad in raw.lower():
            raise RuntimeError(f"forbidden substring {bad!r} found in {path}")
    doc = json.loads(raw)
    if not isinstance(doc, dict) or doc.get("schema") != APPROVED_SCHEMA:
        raise RuntimeError(f"unexpected approved.json schema: {doc.get('schema')!r}")
    entries = doc.get("entries")
    if not isinstance(entries, list) or len(entries) < V2_MIN_ENTRIES:
        raise RuntimeError(
            f"approved.json has {len(entries) if isinstance(entries, list) else 0} entries (< {V2_MIN_ENTRIES})"
        )
    by_id: dict[str, dict[str, Any]] = {}
    seen_masters: set[str] = set()
    for idx, e in enumerate(entries):
        if not isinstance(e, dict):
            raise RuntimeError(f"approved.json entry[{idx}] is not an object")
        eid = str(e.get("id") or "")
        if not ID_RE.match(eid):
            raise RuntimeError(f"approved.json entry[{idx}] invalid id {eid!r}")
        if eid in by_id:
            raise RuntimeError(f"approved.json duplicate id {eid!r}")
        col = str(e.get("collection") or "")
        if col not in ACTIVE_COLLECTIONS:
            raise RuntimeError(f"approved.json {eid}: disallowed collection {col!r}")
        src = str(e.get("source") or "")
        if src not in V2_SOURCES:
            raise RuntimeError(f"approved.json {eid}: disallowed source {src!r}")
        lic = str(e.get("license") or "")
        if lic not in ALLOWED_LICENSES or lic not in V2_LICENSE_URLS:
            raise RuntimeError(f"approved.json {eid}: disallowed license {lic!r}")
        master = str(e.get("master_url") or "")
        thumb = str(e.get("thumb_url") or "")
        if not catalog_url_host_ok(master) or not catalog_url_host_ok(thumb):
            raise RuntimeError(f"approved.json {eid}: URL host not allowlisted")
        if master == thumb:
            raise RuntimeError(f"approved.json {eid}: master_url == thumb_url")
        if "?" in master or "?" in thumb:
            raise RuntimeError(f"approved.json {eid}: URLs must not contain query params")
        if master in seen_masters:
            raise RuntimeError(f"approved.json {eid}: duplicate master_url")
        seen_masters.add(master)
        fx = str(e.get("default_fx") or "none")
        if fx not in ALLOWED_FX:
            raise RuntimeError(f"approved.json {eid}: invalid default_fx {fx!r}")
        tags = e.get("tags")
        if not isinstance(tags, list) or not (1 <= len(tags) <= V2_MAX_TAGS_PER_ENTRY):
            raise RuntimeError(f"approved.json {eid}: tags must have 1..={V2_MAX_TAGS_PER_ENTRY} items")
        for field in (str(e.get("title") or ""), str(e.get("attribution") or ""), src):
            if MUSEUM_JUNK_RE.search(field):
                raise RuntimeError(f"approved.json {eid}: museum scan marker in {field!r}")
        by_id[eid] = e
    return entries, by_id


# ---- Per-host polite pacing + bounded HTTP downloads (no redirects) ----

PACE_GUARD = threading.Lock()
PACE_LOCKS: dict[str, threading.Lock] = {}
PACE_STATE: dict[str, float] = {}
PACED_HOSTS = ("thumb.wikimedia.org", "upload.wikimedia.org", "commons.wikimedia.org", "cdn.esahubble.org")


def pace_host(url: str) -> None:
    host = (urllib.parse.urlparse(url).hostname or "").lower()
    if host not in PACED_HOSTS:
        return
    interval = 0.85 if host == "upload.wikimedia.org" else (0.15 if host == "thumb.wikimedia.org" else 0.25)
    with PACE_GUARD:
        lock = PACE_LOCKS.setdefault(host, threading.Lock())
    with lock:
        last = PACE_STATE.get(host, 0.0)
        wait = last + interval - time.time()
        if wait > 0:
            time.sleep(wait)
        PACE_STATE[host] = time.time()


def headers_for(url: str) -> dict[str, str]:
    host = (urllib.parse.urlparse(url).hostname or "").lower()
    return WM_HEADERS if "wikimedia.org" in host else HTTP_HEADERS


def http_get_bytes(url: str, max_bytes: int, timeout: int = 25, retries: int = 4) -> bytes:
    last_err: Exception | None = None
    for attempt in range(retries):
        try:
            pace_host(url)
            req = urllib.request.Request(url, headers=headers_for(url))
            with http_open(req, timeout=timeout) as resp:
                if resp.status not in (200, 206):
                    raise RuntimeError(f"HTTP {resp.status} for {url}")
                cl = resp.headers.get("Content-Length")
                if cl and cl.isdigit() and int(cl) > max_bytes:
                    raise RuntimeError(f"content-length {cl} > {max_bytes}")
                chunks: list[bytes] = []
                total = 0
                while True:
                    chunk = resp.read(65536)
                    if not chunk:
                        break
                    total += len(chunk)
                    if total > max_bytes:
                        raise RuntimeError(f"stream exceeded {max_bytes}")
                    chunks.append(chunk)
                return b"".join(chunks)
        except urllib.error.HTTPError as exc:
            last_err = exc
            if exc.code in (429, 500, 502, 503, 504) and attempt + 1 < retries:
                time.sleep((4.0 if exc.code == 429 else 1.5) * (attempt + 1))
                continue
            raise
        except (urllib.error.URLError, TimeoutError, RuntimeError) as exc:
            last_err = exc
            if attempt + 1 < retries:
                time.sleep(1.2 * (attempt + 1))
                continue
            raise
    assert last_err is not None
    raise last_err


def stream_download_and_hash(url: str, dest_path: Path, max_bytes: int, timeout: int = 50, retries: int = 4) -> tuple[str, int]:
    last_err: Exception | None = None
    for attempt in range(retries):
        hasher = hashlib.sha256()
        try:
            pace_host(url)
            req = urllib.request.Request(url, headers=headers_for(url))
            total = 0
            with http_open(req, timeout=timeout) as resp:
                if resp.status not in (200, 206):
                    raise RuntimeError(f"HTTP {resp.status} for {url}")
                cl = resp.headers.get("Content-Length")
                if cl and cl.isdigit() and int(cl) > max_bytes:
                    raise RuntimeError(f"content-length {cl} > {max_bytes}")
                with dest_path.open("wb") as fh:
                    while True:
                        chunk = resp.read(131072)
                        if not chunk:
                            break
                        total += len(chunk)
                        if total > max_bytes:
                            raise RuntimeError(f"size > {max_bytes}")
                        hasher.update(chunk)
                        fh.write(chunk)
            return hasher.hexdigest(), total
        except urllib.error.HTTPError as exc:
            last_err = exc
            if dest_path.exists():
                dest_path.unlink()
            if exc.code in (429, 500, 502, 503, 504) and attempt + 1 < retries:
                ra = exc.headers.get("Retry-After") if exc.headers else None
                wait = float(ra) if ra and ra.isdigit() else ((8.0 if exc.code == 429 else 1.5) * (attempt + 1))
                time.sleep(min(wait, 30.0))
                continue
            raise
        except (urllib.error.URLError, TimeoutError, RuntimeError) as exc:
            last_err = exc
            if dest_path.exists():
                dest_path.unlink()
            if attempt + 1 < retries:
                time.sleep(1.2 * (attempt + 1))
                continue
            raise
    assert last_err is not None
    raise last_err


# ---- Image analysis (LQIP, dHash, sRGB luma, dominant color) ----


def srgb_to_linear(arr: "np.ndarray") -> "np.ndarray":
    return np.where(arr <= 0.04045, arr / 12.92, np.power((arr + 0.055) / 1.055, 2.4))


def analyze_image(img: "Image.Image") -> dict[str, Any]:
    """Compute LQIP JPEG (<= 512 b64 chars), 64-bit dHash, linearized luma, and dominant RGB."""
    rgb = img.convert("RGB")

    # 9x8 grayscale dHash (MSB-first 64-bit int & hex)
    gray = rgb.convert("L").resize((9, 8), Image.Resampling.LANCZOS)
    garr = np.asarray(gray, dtype=np.int16)
    bits = 0
    for row in range(8):
        for col in range(8):
            bits = (bits << 1) | (1 if int(garr[row, col]) > int(garr[row, col + 1]) else 0)
    dhash_hex = f"{bits:016x}"

    # sRGB-linearized mean relative luminance + mean RGB
    small = rgb.resize((160, 90), Image.Resampling.BILINEAR)
    srgb = np.asarray(small, dtype=np.float64) / 255.0
    lin = srgb_to_linear(srgb)
    r, g, b = lin[..., 0], lin[..., 1], lin[..., 2]
    luma = float(np.clip((0.2126 * r + 0.7152 * g + 0.0722 * b).mean(), 0.0, 1.0))
    color = [
        int(round(float(c) * 255.0))
        for c in (srgb[..., 0].mean(), srgb[..., 1].mean(), srgb[..., 2].mean())
    ]

    # Stripped LQIP JPEG (<= 512 base64 chars, no data: prefix, no EXIF/COM metadata)
    lqip_b64 = ""
    for size in ((32, 18), (28, 16), (24, 14), (20, 12)):
        tiny = rgb.resize(size, Image.Resampling.LANCZOS)
        tiny.info.clear()
        for quality in (42, 34, 26, 20, 14, 10, 6):
            buf = io.BytesIO()
            tiny.save(buf, format="JPEG", quality=quality, optimize=True)
            encoded = base64.b64encode(buf.getvalue()).decode("ascii")
            if len(encoded) <= MAX_LQIP_B64_LEN:
                lqip_b64 = encoded
                break
        if lqip_b64:
            break
    if not lqip_b64:
        raise RuntimeError("unable to encode LQIP JPEG within 512 base64 chars")

    return {
        "lqip_b64": lqip_b64,
        "dhash64_int": bits,
        "dhash64_hex": dhash_hex,
        "luma": float(f"{luma:.4f}"),
        "color": color,
    }


def evaluate_approved_entry(
    spec: dict[str, Any],
    tmp_dir: Path,
    thumb_save_dir: Path | None = None,
) -> tuple[dict[str, Any] | None, str | None]:
    """Verify live HTTP 200 on both thumb and master, hash master, decode pixels, return metrics."""
    eid = spec["id"]
    deep_space = bool(spec.get("deep_space") or spec["collection"] == "Orbital 8K")
    # 1. Fetch & decode thumbnail (verifies live HTTP 200 on thumb_url)
    try:
        thumb_bytes = http_get_bytes(spec["thumb_url"], max_bytes=V2_THUMB_MAX_BYTES, timeout=25)
        with Image.open(io.BytesIO(thumb_bytes)) as timg:
            timg.load()
            thumb_rgb = timg.convert("RGB")
            metrics = analyze_image(thumb_rgb)
            if thumb_save_dir is not None:
                thumb_rgb.save(thumb_save_dir / f"{eid}.jpg", "JPEG", quality=85)
    except Exception as exc:
        return None, f"{eid}: thumb fetch/decode failed ({exc})"

    min_luma = MIN_LUMA_SPACE if deep_space else MIN_LUMA_LANDSCAPE
    if not (min_luma <= metrics["luma"] <= MAX_LUMA):
        return None, f"{eid}: luma {metrics['luma']:.4f} outside [{min_luma}, {MAX_LUMA}]"

    pop = bin(metrics["dhash64_int"]).count("1")
    if pop < 4 or pop > 60:
        return None, f"{eid}: degenerate dHash popcount {pop}"

    # 2. Stream master image, compute exact SHA-256, and perform full pixel decode
    tmp_file = tmp_dir / f"master-{eid}-{threading.get_ident()}.bin"
    try:
        sha256_hex, size_bytes = stream_download_and_hash(
            spec["master_url"], tmp_file, max_bytes=MAX_MASTER_BYTES, timeout=60
        )
        with Image.open(tmp_file) as mimg:
            width, height = mimg.size
            fmt = (mimg.format or "").upper()
            if fmt not in ("JPEG", "PNG"):
                return None, f"{eid}: unsupported master format {fmt}"
            if width < V2_MIN_WIDTH or height < V2_MIN_HEIGHT or width > V2_MAX_DIM or height > V2_MAX_DIM:
                return None, f"{eid}: dimensions {width}x{height} below {V2_MIN_WIDTH}x{V2_MIN_HEIGHT}"
            aspect_code = v2_aspect_code(width, height)
            if aspect_code is None:
                return None, f"{eid}: non-landscape dimensions {width}x{height}"
            if width * height > 120_000_000:
                return None, f"{eid}: pixel count too large {width}x{height}"
            mimg.load()
    except (Exception, UnidentifiedImageError) as exc:
        return None, f"{eid}: master fetch/decode failed ({exc})"
    finally:
        if tmp_file.exists():
            tmp_file.unlink()

    record = {
        "id": eid,
        "title": v2_clean(spec["title"], 190),
        "source": spec["source"],
        "collection": spec["collection"],
        "kind": "image",
        "master_url": spec["master_url"],
        "thumb_url": spec["thumb_url"],
        "lqip_b64": metrics["lqip_b64"],
        "sha256": sha256_hex,
        "dhash64_hex": metrics["dhash64_hex"],
        "dhash64_int": metrics["dhash64_int"],
        "width": int(width),
        "height": int(height),
        "luma": metrics["luma"],
        "color": metrics["color"],
        "aspect": aspect_code,
        "tags": list(spec["tags"])[:V2_MAX_TAGS_PER_ENTRY],
        "license": spec["license"],
        "attribution": v2_clean(spec["attribution"], 480),
        "default_fx": spec["default_fx"],
        "deep_space": deep_space,
        "size_bytes": size_bytes,
    }
    print(
        f"  [OK] {spec['collection']:14} {eid:36} {width}x{height} ({V2_ASPECT_NAMES[aspect_code]:5}) "
        f"{size_bytes / 1048576:4.1f}MiB luma={metrics['luma']:.4f}",
        flush=True,
    )
    return record, None


def hydrate_approved_entries(
    approved_path: Path,
    thumb_save_dir: Path | None = None,
    workers: int = 4,
) -> list[dict[str, Any]]:
    if np is None or Image is None:
        raise RuntimeError("Pillow/NumPy (office-py) are required to build catalog bundles")
    specs, _ = load_approved_allowlist(approved_path)
    print(f"Hydrating {len(specs)} hand-vetted entries from {approved_path}...", flush=True)
    results: list[dict[str, Any]] = []
    failures: list[str] = []
    with tempfile.TemporaryDirectory(prefix="bp-catalog-approved-") as tmp:
        tmp_dir = Path(tmp)
        with cf.ThreadPoolExecutor(workers) as ex:
            futs = [ex.submit(evaluate_approved_entry, s, tmp_dir, thumb_save_dir) for s in specs]
            for fut in cf.as_completed(futs):
                rec, err = fut.result()
                if err:
                    failures.append(err)
                    print(f"  [FAIL] {err}", flush=True)
                elif rec is not None:
                    results.append(rec)

    if failures:
        raise RuntimeError(
            f"{len(failures)} approved.json entry(s) failed live verification:\n  - "
            + "\n  - ".join(failures)
        )

    results.sort(key=lambda r: r["id"])
    # Verify global uniqueness & dHash Hamming distance > 6 across the entire curated catalog.
    seen_sha: set[str] = set()
    seen_dh: list[tuple[str, int]] = []
    dups: list[str] = []
    for rec in results:
        if rec["sha256"] in seen_sha:
            dups.append(f"duplicate master sha256: {rec['id']}")
        seen_sha.add(rec["sha256"])
        for oid, odh in seen_dh:
            dist = v2_hamming(rec["dhash64_int"], odh)
            if dist <= DEDUP_MAX_HAMMING:
                dups.append(
                    f"near-duplicate dHash (dist={dist} <= {DEDUP_MAX_HAMMING}) between {rec['id']} and {oid}"
                )
        seen_dh.append((rec["id"], rec["dhash64_int"]))
    if dups:
        raise RuntimeError("dedup collisions in approved.json:\n  - " + "\n  - ".join(dups))
    return results


def render_contact_sheet(records: list[dict[str, Any]], thumb_dir: Path, out_path: Path, cols: int = 6) -> None:
    if Image is None or ImageDraw is None:
        raise RuntimeError("Pillow is required to render a contact sheet")
    cw, ch = 320, 214
    rows = max(1, (len(records) + cols - 1) // cols)
    canvas = Image.new("RGB", (cols * cw, rows * ch), (16, 18, 22))
    draw = ImageDraw.Draw(canvas)
    for idx, rec in enumerate(records):
        r, c = divmod(idx, cols)
        x0, y0 = c * cw, r * ch
        tpath = thumb_dir / f"{rec['id']}.jpg"
        if tpath.exists():
            with Image.open(tpath) as im:
                im = im.convert("RGB")
                im.thumbnail((cw - 8, ch - 40), Image.Resampling.LANCZOS)
                canvas.paste(im, (x0 + (cw - im.width) // 2, y0 + 4 + (ch - 40 - im.height) // 2))
        draw.rectangle([x0, y0 + ch - 34, x0 + cw, y0 + ch], fill=(10, 12, 16))
        tier = v2_resolution_tier(rec["width"], rec["height"]) or "?"
        asp = V2_ASPECT_NAMES[rec["aspect"]]
        hdr = f"#{idx + 1:02d} [{rec['collection'][:6]}] {rec['width']}x{rec['height']} {asp} {tier}"
        draw.text((x0 + 6, y0 + ch - 32), hdr[:48], fill=(130, 225, 255))
        draw.text((x0 + 6, y0 + ch - 17), rec["title"][:44], fill=(238, 238, 238))
    out_path.parent.mkdir(parents=True, exist_ok=True)
    canvas.save(out_path, "JPEG", quality=88)
    print(f"Wrote visual QA contact sheet: {out_path} ({len(records)} entries, {canvas.size})", flush=True)


# ---- Catalog v1 serialization & offline verification ----


def canonical_entry_line(entry: dict[str, Any]) -> str:
    parts: list[str] = []
    for key in ENTRY_KEYS:
        val = entry[key]
        if key == "luma":
            encoded = f"{float(val):.4f}"
        elif key in ("width", "height"):
            encoded = str(int(val))
        else:
            encoded = json.dumps(str(val), ensure_ascii=False)
        parts.append(f'"{key}":{encoded}')
    return "{" + ",".join(parts) + "}"


def compute_canonical_digest(
    entries: list[dict[str, Any]],
    revision: int = REVISION,
    generated_at: str = DEFAULT_GENERATED_AT,
) -> str:
    ordered = sorted(entries, key=lambda e: e["id"])
    payload = (
        f"{SCHEMA}\nrevision={int(revision)}\ngenerated_at={generated_at}\n"
        + "\n".join(canonical_entry_line(e) for e in ordered)
    )
    return hashlib.sha256(payload.encode("utf-8")).hexdigest()


def write_v1_index(records: list[dict[str, Any]], index_path: Path, generated_at: str) -> None:
    """Build catalog/v1/index.json from approved records meeting the 4K+ v1 floor."""
    v1_entries: list[dict[str, Any]] = []
    for rec in records:
        if rec["width"] < MIN_WIDTH or rec["height"] < MIN_HEIGHT:
            continue
        v1_entries.append(
            {
                "id": rec["id"],
                "title": rec["title"],
                "source": rec["source"],
                "collection": rec["collection"],
                "kind": "image",
                "master_url": rec["master_url"],
                "thumb_480_url": rec["thumb_url"],
                "lqip_b64": rec["lqip_b64"],
                "sha256": rec["sha256"],
                "dhash64": rec["dhash64_hex"],
                "width": rec["width"],
                "height": rec["height"],
                "luma": rec["luma"],
                "license": rec["license"],
                "attribution": rec["attribution"],
                "default_fx": rec["default_fx"],
            }
        )
    v1_entries.sort(key=lambda e: e["id"])
    digest = compute_canonical_digest(v1_entries, REVISION, generated_at)
    doc = {
        "schema": SCHEMA,
        "revision": REVISION,
        "generated_at": generated_at,
        "signature": {
            "alg": SIGNATURE_ALG,
            "key_id": SIGNATURE_KEY_ID,
            "value_hex": digest,
        },
        "entries": v1_entries,
    }
    index_path.parent.mkdir(parents=True, exist_ok=True)
    raw = json.dumps(doc, ensure_ascii=False, separators=(",", ":")) + "\n"
    raw_bytes = raw.encode("utf-8")
    if len(raw_bytes) > MAX_INDEX_BYTES:
        raise RuntimeError(f"v1 index size {len(raw_bytes)} exceeds ceiling {MAX_INDEX_BYTES}")
    tmp = index_path.with_name(f".{index_path.name}.{os.getpid()}.tmp")
    tmp.write_bytes(raw_bytes)
    os.replace(tmp, index_path)
    print(f"Wrote {index_path} ({len(raw_bytes)} bytes, {len(v1_entries)} entries, rev={REVISION}, digest={digest})")


def verify_index(index_path: Path, approved_path: Path = DEFAULT_APPROVED_PATH) -> int:
    errors: list[str] = []
    try:
        _, approved_by_id = load_approved_allowlist(approved_path)
    except Exception as exc:
        print(f"FAIL: allowlist error: {exc}", file=sys.stderr)
        return 1

    if not index_path.exists():
        print(f"FAIL: missing {index_path}", file=sys.stderr)
        return 1

    raw_bytes = index_path.read_bytes()
    if len(raw_bytes) > MAX_INDEX_BYTES:
        errors.append(f"file size {len(raw_bytes)} bytes exceeds {MAX_INDEX_BYTES} bytes")

    raw_text = raw_bytes.decode("utf-8")
    low_text = raw_text.lower()
    for bad in FORBIDDEN_SUBSTRINGS:
        if bad in low_text:
            errors.append(f"forbidden source substring {bad!r} found in index")
    if "utm_source" in low_text or "utm_campaign" in low_text:
        errors.append("tracking query parameters (utm_*) must be stripped from catalog URLs")

    try:
        doc = json.loads(raw_text)
    except json.JSONDecodeError as exc:
        print(f"FAIL: invalid JSON: {exc}", file=sys.stderr)
        return 1

    if doc.get("schema") != SCHEMA:
        errors.append(f"unexpected schema: {doc.get('schema')!r}")
    if not isinstance(doc.get("revision"), int) or doc["revision"] < REVISION:
        errors.append(f"invalid revision: {doc.get('revision')!r} (expected >= {REVISION})")
    if not isinstance(doc.get("generated_at"), str) or not doc["generated_at"]:
        errors.append("missing generated_at")

    sig = doc.get("signature")
    if not isinstance(sig, dict):
        errors.append("missing signature object")
    else:
        if sig.get("alg") != SIGNATURE_ALG:
            errors.append(f"invalid signature.alg: {sig.get('alg')!r}")
        if sig.get("key_id") != SIGNATURE_KEY_ID:
            errors.append(f"invalid signature.key_id: {sig.get('key_id')!r}")

    entries = doc.get("entries")
    if not isinstance(entries, list):
        errors.append("entries must be a list")
        entries = []

    if len(entries) < MIN_TOTAL_ENTRIES:
        errors.append(f"entry count {len(entries)} < required {MIN_TOTAL_ENTRIES}")

    counts: dict[str, int] = {c: 0 for c in COLLECTIONS}
    seen_ids: set[str] = set()
    seen_sha: set[str] = set()
    seen_titles: set[str] = set()
    seen_dhash: list[tuple[str, str]] = []

    for idx, entry in enumerate(entries):
        if not isinstance(entry, dict):
            errors.append(f"entry[{idx}] is not an object")
            continue
        missing = [k for k in ENTRY_KEYS if k not in entry]
        extra = [k for k in entry.keys() if k not in ENTRY_KEYS]
        if missing:
            errors.append(f"entry[{idx}] missing keys: {missing}")
            continue
        if extra:
            errors.append(f"entry[{idx}] extra keys: {extra}")

        eid = entry["id"]
        if not isinstance(eid, str) or not ID_RE.match(eid):
            errors.append(f"entry[{idx}] invalid id: {eid!r}")
        elif eid in seen_ids:
            errors.append(f"duplicate id: {eid}")
        else:
            seen_ids.add(eid)

        # Strict allowlist enforcement: every entry MUST exist verbatim in catalog/approved.json.
        approved = approved_by_id.get(eid)
        if approved is None:
            errors.append(f"{eid}: NOT present in {approved_path.name}")
        else:
            if entry["master_url"] != approved["master_url"]:
                errors.append(f"{eid}: master_url does not match {approved_path.name}")
            if entry["thumb_480_url"] != approved["thumb_url"]:
                errors.append(f"{eid}: thumb_480_url does not match {approved_path.name}")
            if entry["license"] != approved["license"]:
                errors.append(
                    f"{eid}: license {entry['license']!r} does not match {approved_path.name} ({approved['license']!r})"
                )

        col = entry["collection"]
        if col not in ACTIVE_COLLECTIONS:
            errors.append(f"{eid}: disallowed collection {col!r}")
        else:
            counts[col] += 1

        kind = entry["kind"]
        if kind not in ALLOWED_KINDS:
            errors.append(f"{eid}: invalid kind {kind!r}")

        for text_key, max_len in (("title", 200), ("source", 160), ("attribution", 512)):
            if not clean_field_ok(entry[text_key], max_len):
                errors.append(f"{eid}: invalid {text_key}")
            if MUSEUM_JUNK_RE.search(str(entry[text_key])):
                errors.append(f"{eid}: museum scan marker in {text_key}")
        if not catalog_url_host_ok(entry["master_url"], allow_builtin=(kind == "shader")):
            errors.append(f"{eid}: master_url host/scheme not allowlisted")
        if not catalog_url_host_ok(entry["thumb_480_url"], allow_builtin=False):
            errors.append(f"{eid}: thumb_480_url host/scheme not allowlisted")
        if entry["master_url"] == entry["thumb_480_url"]:
            errors.append(f"{eid}: master_url equals thumb_480_url")
        if "?" in str(entry["master_url"]) or "?" in str(entry["thumb_480_url"]):
            errors.append(f"{eid}: URLs must not carry query parameters")

        title_key = re.sub(r"[^a-z0-9]+", " ", str(entry["title"]).lower()).strip()
        if title_key in seen_titles:
            errors.append(f"{eid}: duplicate normalized title")
        seen_titles.add(title_key)

        lqip = entry["lqip_b64"]
        if not isinstance(lqip, str) or not lqip or lqip.startswith("data:") or len(lqip) > MAX_LQIP_B64_LEN:
            errors.append(f"{eid}: invalid lqip_b64")
        else:
            try:
                decoded = base64.b64decode(lqip, validate=True)
                if not decoded.startswith(b"\xff\xd8"):
                    errors.append(f"{eid}: lqip_b64 is not JPEG data")
            except Exception as exc:
                errors.append(f"{eid}: invalid base64 lqip_b64 ({exc})")

        sha = entry["sha256"]
        if not isinstance(sha, str) or not HEX64_RE.match(sha) or sha == "0" * 64:
            errors.append(f"{eid}: invalid sha256 {sha!r}")
        elif sha in seen_sha:
            errors.append(f"{eid}: duplicate sha256 {sha}")
        else:
            seen_sha.add(sha)

        dh = entry["dhash64"]
        if not isinstance(dh, str) or not HEX16_RE.match(dh):
            errors.append(f"{eid}: invalid dhash64 {dh!r}")
        else:
            for prev_id, prev_dh in seen_dhash:
                dist = hamming_distance(dh, prev_dh)
                if dist <= DEDUP_MAX_HAMMING:
                    errors.append(f"{eid}: dHash distance {dist} <= {DEDUP_MAX_HAMMING} vs {prev_id}")
            seen_dhash.append((eid, dh))

        w, h = entry["width"], entry["height"]
        if not isinstance(w, int) or isinstance(w, bool) or not isinstance(h, int) or isinstance(h, bool):
            errors.append(f"{eid}: width/height must be integers")
        elif w < MIN_WIDTH or h < MIN_HEIGHT or w <= h or w / max(1, h) < 1.3:
            errors.append(f"{eid}: dimensions {w}x{h} fail 4K landscape requirement")

        luma = entry["luma"]
        min_l = MIN_LUMA_SPACE if col == "Orbital 8K" else MIN_LUMA_LANDSCAPE
        if not isinstance(luma, (int, float)) or isinstance(luma, bool) or not (min_l <= float(luma) <= MAX_LUMA):
            errors.append(f"{eid}: luma {luma!r} outside [{min_l}, {MAX_LUMA}]")

        lic = entry["license"]
        if lic not in ALLOWED_LICENSES:
            errors.append(f"{eid}: disallowed license {lic!r}")
        if entry["default_fx"] not in ALLOWED_FX:
            errors.append(f"{eid}: invalid default_fx {entry['default_fx']!r}")

    for col in ACTIVE_COLLECTIONS:
        if counts[col] < MIN_PER_ACTIVE_COLLECTION:
            errors.append(f"collection {col!r} has {counts[col]} entries (< {MIN_PER_ACTIVE_COLLECTION})")

    ids = [e["id"] for e in entries if isinstance(e, dict) and "id" in e]
    if ids != sorted(ids):
        errors.append("entries are not sorted ascending by id")

    if isinstance(sig, dict) and entries and not any("missing keys" in er for er in errors):
        expected = compute_canonical_digest(
            entries,
            int(doc.get("revision") or REVISION),
            str(doc.get("generated_at") or ""),
        )
        if sig.get("value_hex") != expected:
            errors.append(f"signature mismatch: got {sig.get('value_hex')!r}, expected {expected!r}")

    print(f"Verified {index_path}: {len(entries)} entries, {len(raw_bytes)} bytes (allowlist={approved_path.name})")
    for col in ACTIVE_COLLECTIONS:
        print(f"  {col}: {counts[col]}")

    if errors:
        print(f"\nFAIL ({len(errors)} error(s)):", file=sys.stderr)
        for err in errors[:40]:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(f"PASS: schema={SCHEMA}, revision={doc['revision']}, digest={sig['value_hex']}, size={len(raw_bytes)}/{MAX_INDEX_BYTES} bytes")
    return 0


# ---- LZ4 block format (pure Python, compatible with lz4_flex::block::decompress_into) ----


def lz4_block_compress(src: bytes) -> bytes:
    n = len(src)
    out = bytearray()
    if n < 13:
        out.append(min(n, 15) << 4)
        out.extend(src)
        return bytes(out)

    def emit_sequence(lit: bytes, offset: int, match_len: int) -> None:
        lit_len = len(lit)
        ml = match_len - 4
        out.append((min(lit_len, 15) << 4) | min(ml, 15))
        if lit_len >= 15:
            rem = lit_len - 15
            while rem >= 255:
                out.append(255)
                rem -= 255
            out.append(rem)
        out.extend(lit)
        out.append(offset & 0xFF)
        out.append((offset >> 8) & 0xFF)
        if ml >= 15:
            rem = ml - 15
            while rem >= 255:
                out.append(255)
                rem -= 255
            out.append(rem)

    table: dict[bytes, int] = {}
    anchor = 0
    i = 0
    mflimit = n - 12
    matchlimit = n - 5
    while i < mflimit:
        key = src[i : i + 4]
        ref = table.get(key)
        table[key] = i
        if ref is not None and i - ref <= 65535:
            mlen = 4
            while i + mlen < matchlimit and src[ref + mlen] == src[i + mlen]:
                mlen += 1
            emit_sequence(src[anchor:i], i - ref, mlen)
            i += mlen
            anchor = i
            if i < mflimit:
                table[src[i - 2 : i + 2]] = i - 2
        else:
            i += 1
    lit = src[anchor:]
    lit_len = len(lit)
    out.append(min(lit_len, 15) << 4)
    if lit_len >= 15:
        rem = lit_len - 15
        while rem >= 255:
            out.append(255)
            rem -= 255
        out.append(rem)
    out.extend(lit)
    return bytes(out)


def lz4_block_decompress(data: bytes, raw_len: int) -> bytes:
    if raw_len < 0 or raw_len > V2_MAX_INDEX_RAW_BYTES:
        raise ValueError(f"lz4 raw_len {raw_len} out of range")
    out = bytearray()
    i = 0
    n = len(data)
    while i < n:
        token = data[i]
        i += 1
        lit_len = token >> 4
        if lit_len == 15:
            while True:
                if i >= n:
                    raise ValueError("truncated lz4 literal length")
                b = data[i]
                i += 1
                lit_len += b
                if b != 255:
                    break
        if i + lit_len > n:
            raise ValueError("lz4 literal out of bounds")
        if len(out) + lit_len > raw_len:
            raise ValueError("lz4 output exceeds raw_len")
        out.extend(data[i : i + lit_len])
        i += lit_len
        if i >= n:
            break
        if i + 2 > n:
            raise ValueError("truncated lz4 offset")
        offset = data[i] | (data[i + 1] << 8)
        i += 2
        if offset == 0 or offset > len(out):
            raise ValueError("invalid lz4 offset")
        ml = token & 0x0F
        if ml == 15:
            while True:
                if i >= n:
                    raise ValueError("truncated lz4 match length")
                b = data[i]
                i += 1
                ml += b
                if b != 255:
                    break
        ml += 4
        if len(out) + ml > raw_len:
            raise ValueError("lz4 output exceeds raw_len")
        start = len(out) - offset
        if offset >= ml:
            out.extend(out[start : start + ml])
        else:
            pat = bytes(out[start : start + offset])
            q, r = divmod(ml, offset)
            out.extend(pat * q + pat[:r])
    if len(out) != raw_len:
        raise ValueError(f"lz4 decoded {len(out)} bytes, expected {raw_len}")
    return bytes(out)


# ---- Catalog v2 binary codec matching crates/bp-catalog/src/v2_codec.rs ----


def v2_encode_index_raw(entries: list[dict[str, Any]], shard_count: int) -> bytes:
    tags = sorted({t for e in entries for t in e["tags"]})
    licenses = sorted({e["license"] for e in entries})
    sources = sorted({e["source"] for e in entries})
    tag_id = {t: i for i, t in enumerate(tags)}
    lic_id = {l: i for i, l in enumerate(licenses)}
    src_id = {s: i for i, s in enumerate(sources)}
    blob = bytearray()

    def intern(s: str) -> tuple[int, int]:
        b = s.encode("utf-8")
        off = len(blob)
        blob.extend(b)
        return off, len(b)

    tag_refs = [intern(t) for t in tags]
    lic_refs = [intern(l) for l in licenses]
    src_refs = [intern(s) for s in sources]
    entry_refs = [(intern(e["id"]), intern(e["title"])) for e in entries]

    out = bytearray()
    out.extend(V2_INDEX_MAGIC)
    out.extend(
        struct.pack(
            "<HHIHHHHI",
            1,
            0,
            len(entries),
            shard_count,
            len(tags),
            len(licenses),
            len(sources),
            len(blob),
        )
    )
    out.extend(struct.pack("<I", 0))
    for off, ln in tag_refs + lic_refs + src_refs:
        out.extend(struct.pack("<IH", off, ln))
    for e, ((id_off, id_len), (title_off, title_len)) in zip(entries, entry_refs):
        tids = [tag_id[t] for t in e["tags"]][:V2_MAX_TAGS_PER_ENTRY]
        tag_count = len(tids)
        padded = tids + [0] * (V2_MAX_TAGS_PER_ENTRY - tag_count)
        out.extend(
            struct.pack(
                "<IIIIHHHHH4H",
                id_off,
                title_off,
                int(e["width"]),
                int(e["height"]),
                id_len,
                title_len,
                int(round(float(e["luma"]) * 65535.0)),
                int(e["detail_index"]),
                int(e["shard_id"]),
                *padded,
            )
        )
        r, g, b = (int(c) for c in e["color"])
        out.extend(
            bytes(
                [
                    r & 0xFF,
                    g & 0xFF,
                    b & 0xFF,
                    int(e["aspect"]),
                    src_id[e["source"]],
                    lic_id[e["license"]],
                    tag_count,
                    0,
                ]
            )
        )
    out.extend(blob)
    return bytes(out)


def v2_encode_details_raw(shard_id: int, details: list[dict[str, Any]]) -> bytes:
    blob = bytearray()

    def intern(s: str) -> tuple[int, int]:
        b = s.encode("utf-8")
        off = len(blob)
        blob.extend(b)
        return off, len(b)

    recs = []
    for d in details:
        m = intern(d["master_url"])
        t = intern(d["thumb_url"])
        a = intern(d["attribution"])
        l = intern(d["license_url"])
        fx = V2_FX_CYCLE.index(d["default_fx"]) if d["default_fx"] in V2_FX_CYCLE else 0
        sha = bytes.fromhex(d["sha256"])
        recs.append((m, t, a, l, sha, int(d["dhash64"]), fx))
    out = bytearray()
    out.extend(V2_DETAILS_MAGIC)
    out.extend(struct.pack("<HHIHHI", 1, 0, len(details), shard_id, 0, len(blob)))
    out.extend(struct.pack("<Q", 0))
    for m, t, a, l, sha, dhash, fx in recs:
        out.extend(struct.pack("<IHIHIHIH", m[0], m[1], t[0], t[1], a[0], a[1], l[0], l[1]))
        out.extend(sha)
        out.extend(struct.pack("<QB", dhash & 0xFFFFFFFFFFFFFFFF, fx))
        out.extend(b"\x00\x00\x00")
    out.extend(blob)
    return bytes(out)


def v2_manifest_payload(manifest: dict[str, Any]) -> str:
    lines = [
        V2_SCHEMA,
        f"revision={manifest['revision']}",
        f"generated_at={manifest['generated_at']}",
        f"entry_count={manifest['entry_count']}",
        f"index_lz4_sha256={manifest['index_lz4_sha256']}",
        f"index_lz4_bytes={manifest['index_lz4_bytes']}",
        f"index_raw_bytes={manifest['index_raw_bytes']}",
    ]
    for sh in sorted(manifest["details_shards"], key=lambda s: s["shard"]):
        lines.append(
            f"shard={sh['shard']}:{sh['file']}:{sh['sha256']}:{sh['lz4_bytes']}:{sh['raw_bytes']}:{sh['entry_count']}"
        )
    return "\n".join(lines) + "\n"


def write_v2_catalog(records: list[dict[str, Any]], out_dir: Path, generated_at: str) -> dict[str, Any]:
    entries = []
    for rec in sorted(records, key=lambda r: r["id"]):
        entries.append(
            {
                "id": rec["id"],
                "title": rec["title"],
                "source": rec["source"],
                "width": rec["width"],
                "height": rec["height"],
                "luma": rec["luma"],
                "color": rec["color"],
                "aspect": rec["aspect"],
                "tags": rec["tags"],
                "license": rec["license"],
                "details": {
                    "master_url": rec["master_url"],
                    "thumb_url": rec["thumb_url"],
                    "attribution": rec["attribution"],
                    "license_url": V2_LICENSE_URLS[rec["license"]],
                    "sha256": rec["sha256"],
                    "dhash64": rec["dhash64_int"],
                    "default_fx": rec["default_fx"],
                },
            }
        )
    n = len(entries)
    if n < V2_MIN_ENTRIES:
        raise RuntimeError(f"v2 entry count {n} < required {V2_MIN_ENTRIES}")
    shard_count = min(V2_SHARD_COUNT, n)
    chunk = (n + shard_count - 1) // shard_count
    actual_shards = (n + chunk - 1) // chunk
    for i, e in enumerate(entries):
        e["shard_id"] = i // chunk
        e["detail_index"] = i % chunk

    index_raw = v2_encode_index_raw(entries, actual_shards)
    index_lz4 = lz4_block_compress(index_raw)
    if len(index_raw) > V2_MAX_INDEX_RAW_BYTES or len(index_lz4) > V2_MAX_INDEX_LZ4_BYTES:
        raise RuntimeError("index.lz4 exceeds size cap")

    out_dir.parent.mkdir(parents=True, exist_ok=True)
    tmp_out = out_dir.parent / f".{out_dir.name}.tmp.{os.getpid()}"
    if tmp_out.exists():
        shutil.rmtree(tmp_out, ignore_errors=True)
    tmp_out.mkdir(parents=True, exist_ok=True)
    shard_refs: list[dict[str, Any]] = []
    details_lz4_total = 0
    details_raw_total = 0
    written_names: set[str] = {"index.lz4", "manifest.json"}
    try:
        for s in range(actual_shards):
            shard_entries = [e for e in entries if e["shard_id"] == s]
            details = [e["details"] for e in shard_entries]
            raw = v2_encode_details_raw(s, details)
            lz4 = lz4_block_compress(raw)
            fname = f"details-{s:02d}.lz4"
            (tmp_out / fname).write_bytes(lz4)
            written_names.add(fname)
            shard_refs.append(
                {
                    "shard": s,
                    "file": fname,
                    "sha256": hashlib.sha256(lz4).hexdigest(),
                    "lz4_bytes": len(lz4),
                    "raw_bytes": len(raw),
                    "entry_count": len(details),
                }
            )
            details_lz4_total += len(lz4)
            details_raw_total += len(raw)

        (tmp_out / "index.lz4").write_bytes(index_lz4)
        manifest: dict[str, Any] = {
            "schema": V2_SCHEMA,
            "revision": V2_REVISION,
            "generated_at": generated_at,
            "entry_count": n,
            "index_lz4_sha256": hashlib.sha256(index_lz4).hexdigest(),
            "index_lz4_bytes": len(index_lz4),
            "index_raw_bytes": len(index_raw),
            "details_shards": shard_refs,
        }
        digest = hashlib.sha256(v2_manifest_payload(manifest).encode("utf-8")).hexdigest()
        manifest["signature"] = {
            "alg": "sha256-digest",
            "key_id": V2_SIGNATURE_KEY_ID,
            "value_hex": digest,
        }
        manifest_bytes = (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
        if len(manifest_bytes) > V2_MAX_MANIFEST_BYTES:
            raise RuntimeError("manifest exceeds 256 KiB cap")
        (tmp_out / "manifest.json").write_bytes(manifest_bytes)

        out_dir.mkdir(parents=True, exist_ok=True)
        for f in sorted(tmp_out.iterdir()):
            if f.name == "manifest.json":
                continue
            os.replace(f, out_dir / f.name)
        os.replace(tmp_out / "manifest.json", out_dir / "manifest.json")
        for stale in out_dir.glob("details-*.lz4"):
            if stale.name not in written_names:
                stale.unlink()
    finally:
        shutil.rmtree(tmp_out, ignore_errors=True)

    by_res: dict[str, int] = {}
    by_aspect: dict[str, int] = {}
    by_source: dict[str, int] = {}
    by_license: dict[str, int] = {}
    for e in entries:
        tier = v2_resolution_tier(e["width"], e["height"]) or "other"
        by_res[tier] = by_res.get(tier, 0) + 1
        an = V2_ASPECT_NAMES[e["aspect"]]
        by_aspect[an] = by_aspect.get(an, 0) + 1
        by_source[e["source"]] = by_source.get(e["source"], 0) + 1
        by_license[e["license"]] = by_license.get(e["license"], 0) + 1

    report = {
        "schema": "rastra.catalog.v2.report",
        "revision": V2_REVISION,
        "generated_at": generated_at,
        "source_allowlist": "catalog/approved.json",
        "entry_count": n,
        "index_lz4_bytes": len(index_lz4),
        "index_raw_bytes": len(index_raw),
        "index_lz4_sha256": manifest["index_lz4_sha256"],
        "details_shards": len(shard_refs),
        "details_lz4_bytes": details_lz4_total,
        "details_raw_bytes": details_raw_total,
        "by_resolution": dict(sorted(by_res.items())),
        "by_aspect": dict(sorted(by_aspect.items())),
        "by_source": dict(sorted(by_source.items())),
        "by_license": dict(sorted(by_license.items())),
        "policy": {
            "curation_mode": "hand-vetted allowlist only (zero bulk scraping)",
            "license_whitelist": sorted(ALLOWED_LICENSES),
            "min_master": f"{V2_MIN_WIDTH}x{V2_MIN_HEIGHT}",
            "deep_space_min_luma": MIN_LUMA_SPACE,
            "sources": list(V2_SOURCES),
            "excluded": [
                "Bulk Wikimedia street/vehicle/building dumps",
                "Pexels",
                "Unsplash",
                "Pixabay",
                "Wallhaven",
                "CC-BY-SA",
                "CC-BY-NC",
                "CC-BY-ND",
                "Museum object scans & paintings",
            ],
        },
    }
    report_path = out_dir / "curation-report.json"
    tmp_report = out_dir / f".curation-report.json.{os.getpid()}.tmp"
    tmp_report.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    os.replace(tmp_report, report_path)
    print(
        f"Wrote v2 {out_dir}: entries={n} rev={V2_REVISION} shards={len(shard_refs)} "
        f"index_lz4={len(index_lz4)}B details_lz4={details_lz4_total}B digest={digest}"
    )
    return report


def v2_parse_index_raw(raw: bytes) -> tuple[list[dict[str, Any]], list[str], list[str], list[str], int]:
    if len(raw) < V2_INDEX_HEADER_SIZE or raw[:8] != V2_INDEX_MAGIC:
        raise ValueError("index magic mismatch")
    version, flags, entry_count, shard_count, tag_count, lic_count, src_count, blob_len = struct.unpack(
        "<HHIHHHHI", raw[8:28]
    )
    if version != 1 or flags != 0:
        raise ValueError("index version/flags invalid")
    if not (1 <= entry_count <= V2_MAX_ENTRIES) or not (1 <= shard_count <= 64):
        raise ValueError("index counts out of range")
    tables = (tag_count + lic_count + src_count) * 6
    blob_off = V2_INDEX_HEADER_SIZE + tables + entry_count * V2_INDEX_RECORD_SIZE
    if blob_off + blob_len != len(raw):
        raise ValueError("index layout length mismatch")
    blob = raw[blob_off:]

    def tstr(off: int, ln: int, max_len: int = 2048) -> str:
        if off + ln > len(blob) or ln == 0 or ln > max_len:
            raise ValueError(f"string ref out of range ({off}, {ln})")
        s = blob[off : off + ln].decode("utf-8")
        if not s or any(ord(c) < 0x20 or ord(c) == 0x7F for c in s):
            raise ValueError("empty/control string")
        return s

    cur = V2_INDEX_HEADER_SIZE
    tags, licenses, sources = [], [], []
    for arr, count in ((tags, tag_count), (licenses, lic_count), (sources, src_count)):
        for _ in range(count):
            off, ln = struct.unpack("<IH", raw[cur : cur + 6])
            cur += 6
            arr.append(tstr(off, ln, 96))
    for lic in licenses:
        if lic not in ALLOWED_LICENSES:
            raise ValueError(f"license not whitelisted: {lic!r}")

    entries: list[dict[str, Any]] = []
    prev_id = ""
    for _ in range(entry_count):
        id_off, title_off, w, h, id_len, title_len, luma16, detail_index, shard_id, *rest = struct.unpack(
            "<IIIIHHHHH4H", raw[cur : cur + 34]
        )
        rgb = raw[cur + 34 : cur + 37]
        aspect_code, src_code, lic_code, tag_count_e, _res = raw[cur + 37 : cur + 42]
        cur += V2_INDEX_RECORD_SIZE
        eid = tstr(id_off, id_len, 96)
        title = tstr(title_off, title_len, 200)
        if not ID_RE.match(eid) or eid <= prev_id:
            raise ValueError(f"entry id invalid/unsorted: {eid!r}")
        prev_id = eid
        if w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT or w > V2_MAX_DIM or h > V2_MAX_DIM:
            raise ValueError(f"{eid}: dims out of range {w}x{h}")
        if v2_aspect_code(w, h) != aspect_code:
            raise ValueError(f"{eid}: aspect mismatch ({w}x{h}, code={aspect_code})")
        if shard_id >= shard_count or src_code >= src_count or lic_code >= lic_count or tag_count_e > V2_MAX_TAGS_PER_ENTRY:
            raise ValueError(f"{eid}: code out of range")
        tids = rest[:tag_count_e]
        if any(t >= tag_count for t in tids):
            raise ValueError(f"{eid}: tag id out of range")
        entries.append(
            {
                "id": eid,
                "title": title,
                "width": w,
                "height": h,
                "luma": luma16 / 65535.0,
                "detail_index": detail_index,
                "shard_id": shard_id,
                "tags": [tags[t] for t in tids],
                "color": list(rgb),
                "aspect": aspect_code,
                "source": sources[src_code],
                "license": licenses[lic_code],
            }
        )
    if cur != blob_off:
        raise ValueError("entry table overruns blob")
    return entries, tags, licenses, sources, shard_count


def v2_parse_details_raw(raw: bytes, shard_ref: dict[str, Any]) -> list[dict[str, Any]]:
    if len(raw) < V2_DETAILS_HEADER_SIZE or raw[:8] != V2_DETAILS_MAGIC:
        raise ValueError("details magic mismatch")
    version, flags, entry_count, shard_id, _r1, blob_len = struct.unpack("<HHIHHI", raw[8:24])
    if version != 1 or flags != 0:
        raise ValueError("details version/flags invalid")
    if entry_count != shard_ref["entry_count"] or shard_id != shard_ref["shard"]:
        raise ValueError("details shard header mismatch")
    records_end = V2_DETAILS_HEADER_SIZE + entry_count * V2_DETAILS_RECORD_SIZE
    if records_end + blob_len != len(raw):
        raise ValueError("details layout length mismatch")
    blob = raw[records_end:]

    def tstr(off: int, ln: int, max_len: int = 2048) -> str:
        if off + ln > len(blob) or ln == 0 or ln > max_len:
            raise ValueError("details string ref out of range")
        s = blob[off : off + ln].decode("utf-8")
        if not s or any(ord(c) < 0x20 or ord(c) == 0x7F for c in s):
            raise ValueError("empty/control details string")
        return s

    cur = V2_DETAILS_HEADER_SIZE
    out: list[dict[str, Any]] = []
    for _ in range(entry_count):
        m_off, m_len, t_off, t_len, a_off, a_len, l_off, l_len = struct.unpack("<IHIHIHIH", raw[cur : cur + 24])
        sha = raw[cur + 24 : cur + 56].hex()
        dhash, fx = struct.unpack("<QB", raw[cur + 56 : cur + 65])
        cur += V2_DETAILS_RECORD_SIZE
        master = tstr(m_off, m_len, 2048)
        thumb = tstr(t_off, t_len, 2048)
        attribution = tstr(a_off, a_len, 512)
        lic_url = tstr(l_off, l_len, 512)
        if not catalog_url_host_ok(master) or not catalog_url_host_ok(thumb):
            raise ValueError(f"details URL host rejected: {master}")
        if not lic_url.startswith("https://") or len(sha) != 64 or sha == "0" * 64 or fx >= len(V2_FX_CYCLE):
            raise ValueError("invalid details record fields")
        out.append(
            {
                "master_url": master,
                "thumb_url": thumb,
                "attribution": attribution,
                "license_url": lic_url,
                "sha256": sha,
                "dhash64": dhash,
                "default_fx": V2_FX_CYCLE[fx],
            }
        )
    return out


def verify_v2(out_dir: Path, approved_path: Path = DEFAULT_APPROVED_PATH) -> int:
    errors: list[str] = []
    try:
        _, approved_by_id = load_approved_allowlist(approved_path)
    except Exception as exc:
        print(f"FAIL: allowlist error: {exc}", file=sys.stderr)
        return 1

    manifest_path = out_dir / "manifest.json"
    if not manifest_path.exists():
        print(f"FAIL: missing {manifest_path}", file=sys.stderr)
        return 1
    manifest_bytes = manifest_path.read_bytes()
    if len(manifest_bytes) > V2_MAX_MANIFEST_BYTES:
        errors.append(f"manifest size {len(manifest_bytes)} exceeds {V2_MAX_MANIFEST_BYTES}")
    try:
        manifest = json.loads(manifest_bytes.decode("utf-8"))
    except Exception as exc:
        print(f"FAIL: invalid manifest JSON: {exc}", file=sys.stderr)
        return 1

    if manifest.get("schema") != V2_SCHEMA:
        errors.append(f"unexpected schema {manifest.get('schema')!r}")
    rev = manifest.get("revision")
    if not isinstance(rev, int) or isinstance(rev, bool) or rev < V2_REVISION:
        errors.append(f"invalid revision {rev!r} (expected >= {V2_REVISION})")
    ec = manifest.get("entry_count")
    if not isinstance(ec, int) or isinstance(ec, bool) or not (V2_MIN_ENTRIES <= ec <= V2_MAX_ENTRIES):
        errors.append(f"entry_count {ec!r} outside {V2_MIN_ENTRIES}..={V2_MAX_ENTRIES}")
    if not HEX64_RE.match(str(manifest.get("index_lz4_sha256") or "")):
        errors.append("invalid index_lz4_sha256")
    shards = manifest.get("details_shards")
    if not isinstance(shards, list) or not (1 <= len(shards) <= 64):
        errors.append("details_shards must be 1..64 shards")
        shards = []
    if shards and sum(int(sh.get("entry_count") or 0) for sh in shards if isinstance(sh, dict)) != ec:
        errors.append("shard entry_count sum != entry_count")

    sig = manifest.get("signature")
    if not isinstance(sig, dict) or sig.get("alg") != "sha256-digest" or sig.get("key_id") != V2_SIGNATURE_KEY_ID:
        errors.append("invalid signature block")
        sig = {}
    expected_digest = hashlib.sha256(v2_manifest_payload(manifest).encode("utf-8")).hexdigest()
    if sig.get("value_hex") != expected_digest:
        errors.append(f"manifest digest mismatch: {sig.get('value_hex')!r} != {expected_digest!r}")

    entries: list[dict[str, Any]] = []
    index_lz4 = b""
    try:
        index_lz4 = (out_dir / "index.lz4").read_bytes()
        if len(index_lz4) != manifest.get("index_lz4_bytes"):
            errors.append("index.lz4 size mismatch")
        if hashlib.sha256(index_lz4).hexdigest() != manifest.get("index_lz4_sha256"):
            errors.append("index.lz4 sha256 mismatch")
        raw = lz4_block_decompress(index_lz4, int(manifest.get("index_raw_bytes") or 0))
        entries, _tags, _licenses, sources, shard_count = v2_parse_index_raw(raw)
        if len(entries) != ec:
            errors.append("index entry count != manifest entry_count")
        if shard_count != len(shards):
            errors.append("index shard_count != manifest shards")
        bad_sources = [s for s in sources if s not in V2_SOURCES]
        if bad_sources:
            errors.append(f"non-whitelisted v2 source(s): {bad_sources}")
    except Exception as exc:
        errors.append(f"index error: {exc}")

    all_details: list[dict[str, Any]] = []
    details_lz4_total = 0
    for sh in shards:
        p = out_dir / str(sh.get("file"))
        try:
            comp = p.read_bytes()
            details_lz4_total += len(comp)
            if len(comp) != sh.get("lz4_bytes") or hashlib.sha256(comp).hexdigest() != sh.get("sha256"):
                errors.append(f"{p.name}: size/sha256 mismatch")
            raw = lz4_block_decompress(comp, int(sh.get("raw_bytes") or 0))
            all_details.extend(v2_parse_details_raw(raw, sh))
        except Exception as exc:
            errors.append(f"{p.name}: {exc}")

    seen_sha: set[str] = set()
    seen_dh: list[tuple[str, int]] = []
    for e in entries:
        for text in [e["id"], e["title"], e["source"], e["license"], *e["tags"]]:
            if contains_forbidden(text):
                errors.append(f"{e['id']}: forbidden substring in {text!r}")
            if MUSEUM_JUNK_RE.search(text):
                errors.append(f"{e['id']}: museum scan marker in {text!r}")
        offset = sum(int(s["entry_count"]) for s in shards[: e["shard_id"]]) + e["detail_index"]
        if offset >= len(all_details):
            errors.append(f"{e['id']}: details record missing")
            continue
        d = all_details[offset]

        # Strict allowlist enforcement: every entry MUST exist verbatim in catalog/approved.json.
        approved = approved_by_id.get(e["id"])
        if approved is None:
            errors.append(f"{e['id']}: NOT present in {approved_path.name}")
        else:
            if d["master_url"] != approved["master_url"]:
                errors.append(f"{e['id']}: master_url does not match {approved_path.name}")
            if d["thumb_url"] != approved["thumb_url"]:
                errors.append(f"{e['id']}: thumb_url does not match {approved_path.name}")
            if e["license"] != approved["license"]:
                errors.append(
                    f"{e['id']}: license {e['license']!r} does not match {approved_path.name} ({approved['license']!r})"
                )
            expected_lic_url = V2_LICENSE_URLS.get(approved["license"])
            if expected_lic_url and d["license_url"] != expected_lic_url:
                errors.append(
                    f"{e['id']}: license_url {d['license_url']!r} does not match {approved_path.name}"
                )

        min_l = MIN_LUMA_SPACE if (approved and approved.get("deep_space")) else MIN_LUMA_LANDSCAPE
        if not (min_l <= float(e["luma"]) <= MAX_LUMA):
            errors.append(f"{e['id']}: luma {e['luma']:.4f} outside [{min_l}, {MAX_LUMA}]")
        if d["master_url"] == d["thumb_url"]:
            errors.append(f"{e['id']}: master_url == thumb_url")
        if MUSEUM_JUNK_RE.search(d["attribution"]):
            errors.append(f"{e['id']}: museum junk attribution")
        if d["sha256"] in seen_sha:
            errors.append(f"{e['id']}: duplicate master sha256")
        seen_sha.add(d["sha256"])
        dh = int(d["dhash64"])
        for oid, odh in seen_dh:
            if v2_hamming(dh, odh) <= V2_DEDUP_MAX_HAMMING:
                errors.append(f"{e['id']}: near-duplicate dHash vs {oid}")
        seen_dh.append((e["id"], dh))

    by_res: dict[str, int] = {}
    by_aspect: dict[str, int] = {}
    by_source: dict[str, int] = {}
    by_license: dict[str, int] = {}
    for e in entries:
        tier = v2_resolution_tier(e["width"], e["height"]) or "other"
        by_res[tier] = by_res.get(tier, 0) + 1
        an = V2_ASPECT_NAMES[e["aspect"]]
        by_aspect[an] = by_aspect.get(an, 0) + 1
        by_source[e["source"]] = by_source.get(e["source"], 0) + 1
        by_license[e["license"]] = by_license.get(e["license"], 0) + 1
    if entries:
        if not all(by_aspect.get(k, 0) > 0 for k in ("16:9", "16:10", "21:9")):
            errors.append(f"aspect mix must cover 16:9, 16:10 and 21:9: {by_aspect}")
        if not all(by_res.get(k, 0) > 0 for k in ("1080p+", "2K+", "4K+")):
            errors.append(f"resolution mix must cover 1080p+, 2K+ and 4K+: {by_res}")

    print(
        f"Verified v2 {out_dir}: {len(entries)} entries, rev={manifest.get('revision')}, "
        f"index_lz4={len(index_lz4)}B, details_lz4={details_lz4_total}B (allowlist={approved_path.name})"
    )
    print(f"  resolution: {dict(sorted(by_res.items()))}")
    print(f"  aspect: {dict(sorted(by_aspect.items()))}")
    print(f"  source: {dict(sorted(by_source.items()))}")
    print(f"  license: {dict(sorted(by_license.items()))}")
    if errors:
        print(f"\nFAIL ({len(errors)} error(s)):", file=sys.stderr)
        for err in errors[:40]:
            print(f"  - {err}", file=sys.stderr)
        return 1
    print(f"PASS: schema={V2_SCHEMA}, revision={manifest['revision']}, digest={expected_digest}")
    return 0


def run_build(
    *,
    approved_path: Path,
    index_path: Path,
    v2_dir: Path,
    build_v1: bool,
    build_v2: bool,
    generated_at: str,
    contact_sheet: Path | None,
) -> int:
    with tempfile.TemporaryDirectory(prefix="bp-catalog-thumbs-") as ttmp:
        thumb_dir = Path(ttmp) if contact_sheet is not None else None
        records = hydrate_approved_entries(approved_path, thumb_save_dir=thumb_dir)
        if contact_sheet is not None and thumb_dir is not None:
            render_contact_sheet(records, thumb_dir, contact_sheet)
        if build_v1:
            write_v1_index(records, index_path, generated_at)
        if build_v2:
            write_v2_catalog(records, v2_dir, generated_at)
    rc = 0
    if build_v1:
        rc |= verify_index(index_path, approved_path)
    if build_v2:
        rc |= verify_v2(v2_dir, approved_path)
    return rc


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Build and verify Rastra catalog/v1 and catalog/v2 exclusively from catalog/approved.json"
    )
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--refresh", action="store_true", help="Build catalog/v1/index.json from approved.json")
    mode.add_argument("--verify", action="store_true", help="Offline verification (with --v2 verifies catalog/v2)")
    mode.add_argument("--both", action="store_true", help="Build BOTH catalog/v1 and catalog/v2 in one hydration pass")
    parser.add_argument("--v2", action="store_true", help="Catalog v2 mode (build with --v2 or verify with --v2 --verify)")
    parser.add_argument("--approved", type=Path, default=DEFAULT_APPROVED_PATH, help="Path to catalog/approved.json")
    parser.add_argument("--v2-dir", type=Path, default=V2_DEFAULT_DIR, help="Catalog v2 output directory")
    parser.add_argument("--index", type=Path, default=DEFAULT_INDEX_PATH, help="Path to catalog/v1/index.json")
    parser.add_argument("--generated-at", default=DEFAULT_GENERATED_AT, help="Deterministic ISO-8601 timestamp")
    parser.add_argument("--contact-sheet", type=Path, default=None, help="Optional JPEG contact sheet output path for visual QA")
    args = parser.parse_args(argv)

    if args.both:
        return run_build(
            approved_path=args.approved,
            index_path=args.index,
            v2_dir=args.v2_dir,
            build_v1=True,
            build_v2=True,
            generated_at=args.generated_at,
            contact_sheet=args.contact_sheet,
        )
    if args.v2:
        if args.verify:
            return verify_v2(args.v2_dir, args.approved)
        return run_build(
            approved_path=args.approved,
            index_path=args.index,
            v2_dir=args.v2_dir,
            build_v1=False,
            build_v2=True,
            generated_at=args.generated_at,
            contact_sheet=args.contact_sheet,
        )
    if args.verify:
        return verify_index(args.index, args.approved)
    return run_build(
        approved_path=args.approved,
        index_path=args.index,
        v2_dir=args.v2_dir,
        build_v1=True,
        build_v2=False,
        generated_at=args.generated_at,
        contact_sheet=args.contact_sheet,
    )


if __name__ == "__main__":
    raise SystemExit(main())
