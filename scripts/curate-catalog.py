#!/usr/bin/env python3
"""Curate and verify Rastra catalog/v1/index.json (schema rastra.catalog.v1).

Usage (run via office-py, which provides Pillow + NumPy):
    office-py scripts/curate-catalog.py --refresh
    office-py scripts/curate-catalog.py --verify
    office-py scripts/curate-catalog.py --refresh --generated-at 2026-12-25T00:00:00Z

Design invariants:
- 50+ real, HTTP-200 verified entries across 5 collections (>= 10 each).
- Strict license whitelist; zero Pexels, Unsplash, Pixabay, or Wallhaven entries.
- Master image dimensions verified by actual PIL decode (>= 3840x2160).
- Exact SHA-256 computed by streaming master bytes into a temporary directory
  (deleted immediately after hashing; no large media stored in the repo).
- Thumb-480 metrics: JPEG LQIP (<= 512 base64 chars, no data: prefix),
  9x8 grayscale dHash (16 lowercase hex), sRGB-linearized mean relative
  luminance (luma, 4 decimals), and OKLab mean chroma guardrail [0.02, 0.22].
- Deduplication: exact sha256 match and dHash Hamming distance <= 6 rejected.
- Canonical digest signature matches crates/bp-catalog bit-for-bit.
"""

from __future__ import annotations

import argparse
import base64
import concurrent.futures as cf
import csv
import hashlib
import html
import io
import json
import os
import re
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

import numpy as np
from PIL import Image, UnidentifiedImageError

# Allow very large museum/space JPEG masters while staying bounded.
Image.MAX_IMAGE_PIXELS = 250_000_000

SCHEMA = "rastra.catalog.v1"
REVISION = 1
DEFAULT_GENERATED_AT = "2026-12-25T00:00:00Z"
SIGNATURE_ALG = "sha256-digest"
SIGNATURE_KEY_ID = "catalog-v1"

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_INDEX_PATH = REPO_ROOT / "catalog" / "v1" / "index.json"

MIN_TOTAL_ENTRIES = 50
MIN_PER_COLLECTION = 10
TARGET_PER_COLLECTION = 12
MAX_INDEX_BYTES = 300 * 1024  # 300 KB ceiling
MAX_MASTER_BYTES = 64 * 1024 * 1024  # 64 MiB cap per image master
PREFILTER_MAX_BYTES = 24 * 1024 * 1024  # Keep refresh fast; well under 64 MiB cap
MAX_LQIP_B64_LEN = 512
MIN_WIDTH = 3840
MIN_HEIGHT = 2160
MIN_CHROMA = 0.02
MAX_CHROMA = 0.22
DEDUP_MAX_HAMMING = 6

COLLECTIONS = (
    "Swiss Concrete",
    "Alpine Mist",
    "Orbital 8K",
    "Kinetic Silk",
    "Museum CC0",
)

ALLOWED_LICENSES = frozenset(
    {
        "Public Domain",
        "US-PD",
        "CC0-1.0",
        "CC-BY-4.0",
        "MIT",
        "BSD-3-Clause",
        "Apache-2.0",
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

HTTP_HEADERS = {
    "User-Agent": "RastraCatalog/1.0 (+https://github.com/azixxxxx/rastra)",
    "Accept": "*/*",
}
# Wikimedia CDN applies a UA-specific throttle to the v1.0 UA string after heavy bursts;
# v1.1 remains descriptive and policy-compliant.
WM_HEADERS = {
    "User-Agent": "RastraCatalog/1.1 (https://github.com/azixxxxx/rastra)",
    "Accept": "*/*",
}
AIC_HEADERS = {
    **HTTP_HEADERS,
    "AIC-User-Agent": "RastraCatalog/1.0 (+https://github.com/azixxxxx/rastra)",
}

COLLECTION_FX_CYCLE = {
    "Orbital 8K": ("ascii", "dither", "none", "bloom"),
    "Museum CC0": ("halftone", "grain", "none"),
    "Swiss Concrete": ("braille", "dither", "ascii"),
    "Alpine Mist": ("grain", "none", "dither"),
    "Kinetic Silk": ("chromatic", "ascii", "bloom"),
}

# Curated seed list of famous public-domain Met Open Access object IDs (landscape-leaning).
MET_SEED_IDS = (
    436535,  # Van Gogh - Wheat Field with Cypresses
    436532,  # Van Gogh - Self-Portrait with a Straw Hat (fallback if high-res)
    436524,  # Van Gogh - Sunflowers
    436528,  # Van Gogh - Irises
    436530,  # Van Gogh - Olive Trees
    436531,  # Van Gogh - Cypresses
    436529,  # Van Gogh - First Steps
    436533,  # Van Gogh - Shoes
    436527,  # Van Gogh - L'Arlesienne
    437127,  # Monet - Bridge over a Pond of Water Lilies
    437133,  # Monet - Garden at Sainte-Adresse
    437126,  # Monet - The Manneporte near Etretat
    437129,  # Monet - La Grenouillere
    437119,  # Monet - Autumn Effect at Argenteuil
    437122,  # Monet - Boats at Rest, Petit-Gennevilliers
    437125,  # Monet - The Cliffs at Etretat
    437131,  # Monet - The Parc Monceau
    437116,  # Monet - Poppy Field
    437118,  # Monet - Camille Monet on a Garden Bench
    437120,  # Monet - Bouquet of Sunflowers
    437130,  # Monet - Still Life with Apples and Grapes
    45434,   # Hokusai - Under the Wave off Kanagawa (Great Wave)
    45435,   # Hokusai - Fine Wind, Clear Morning
    45436,   # Hokusai - Kajikazawa in Kai Province
    56883,   # Hiroshige - Sudden Shower over Shin-Ohashi Bridge
    435882,  # Canaletto - The Grand Canal
    435877,  # Canaletto - Piazza San Marco
    435844,  # Bruegel - The Harvesters
    437853,  # Turner - The Grand Canal, Venice
    437854,  # Turner - Whalers
    436121,  # David - The Death of Socrates
    436105,  # Courbet - The Calm Sea
    436004,  # Constable - Salisbury Cathedral
    436002,  # Constable - View on the Stour
    10154,   # Bierstadt - The Rocky Mountains, Lander's Peak
    10481,   # Church - Heart of the Andes
    10497,   # Cole - The Oxbow
    11122,   # Homer - The Gulf Stream
    11131,   # Homer - Northeaster
    11128,   # Homer - Moonlight, Wood's Island Light
    11133,   # Homer - Prisoners from the Front
    11292,   # Kensett - Lake George
    437329,  # Pissarro - The Boulevard Montmartre on a Winter Morning
    437326,  # Pissarro - Jalais Hill, Pontoise
    437669,  # Sisley - View of the Saint-Martin Canal
    437666,  # Sisley - Flood at Port-Marly
    435868,  # Cezanne - The Gulf of Marseille
    435873,  # Cezanne - Mont Sainte-Victoire
    435997,  # Corot - Ville d'Avray
    437419,  # Renoir - By the Seashore
    437422,  # Renoir - Oarsmen at Chatou
    437490,  # Rousseau - The Repast of the Lion
    437489,  # Rousseau - The Dream
    436446,  # Friedrich - Two Men Contemplating the Moon
    436838,  # Leutze - Washington Crossing the Delaware
    437654,  # Seurat - Circus Sideshow
    437658,  # Seurat - Study for A Sunday on La Grande Jatte
    437879,  # Vermeer - Young Woman with a Water Pitcher
    437397,  # Rembrandt - Aristotle with a Bust of Homer
    436965,  # Manet - Boating
    436947,  # Manet - The Dead Toreador
    436155,  # Degas - The Dance Class
    436139,  # Degas - Dancers Practicing at the Barre
)

# Optional AIC IIIF seed IDs (included only if HTTP 200 and >= 3840x2160).
AIC_SEED_IDS = (
    27992,   # Seurat - A Sunday on La Grande Jatte
    16568,   # Monet - Water Lilies
    111628,  # Hopper - Nighthawks
    146701,  # Hokusai - Under the Wave off Kanagawa
    6565,    # Caillebotte - Paris Street; Rainy Day
)

NASA_ORBITAL_QUERIES = (
    "james webb nebula",
    "james webb galaxy",
    "hubble nebula",
    "hubble deep field",
    "earth from space station",
    "saturn cassini rings",
    "jupiter juno clouds",
    "mars perseverance horizon",
)

NASA_KINETIC_QUERIES = (
    "aurora borealis space station",
    "earth clouds ocean swirl",
    "hurricane eye from space",
)

WM_CATEGORY_SOURCES = {
    "Swiss Concrete": (
        "Category:Brutalist_architecture",
        "Category:Brutalist_architecture_in_Switzerland",
        "Category:Modernist_architecture_in_Switzerland",
        "Category:Exposed_concrete",
        "Category:Concrete_bridges_in_Switzerland",
        "Category:Concrete_buildings",
        "Category:Concrete_architecture",
        "Category:Architecture_in_Zurich",
        "Category:Architecture_in_Basel",
        "Category:Architecture_in_Geneva",
        "Category:Le_Corbusier",
        "Category:Minimalist_architecture",
    ),
    "Alpine Mist": (
        "Category:Mist_in_the_Alps",
        "Category:Fog_in_mountains",
        "Category:Swiss_Alps",
        "Category:Dolomites",
        "Category:Matterhorn",
        "Category:Misty_landscapes",
        "Category:Mountain_peaks_of_Switzerland",
        "Category:Glaciers_of_Switzerland",
        "Category:Fjords_of_Norway",
        "Category:Valleys_of_Switzerland",
        "Category:Lakes_of_Switzerland",
    ),
    "Kinetic Silk": (
        "Category:Aurora_borealis",
        "Category:Ocean_waves",
        "Category:Waterfalls_in_Iceland",
        "Category:Long_exposure_photography_of_water",
        "Category:Cloudscapes",
        "Category:Sand_dunes",
        "Category:Lava_flows",
        "Category:Aerial_photographs_of_rivers",
        "Category:Abstract_art",
        "Category:Silk_textures",
        "Category:Nebulae",
    ),
}


def canonical_entry_line(entry: dict[str, Any]) -> str:
    """Emit the exact compact canonical JSON line shared with crates/bp-catalog."""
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


def compute_canonical_digest(entries: list[dict[str, Any]]) -> str:
    """Compute lowercase SHA-256 hex digest over id-sorted canonical entry lines."""
    ordered = sorted(entries, key=lambda e: e["id"])
    payload = "\n".join(canonical_entry_line(e) for e in ordered)
    return hashlib.sha256(payload.encode("utf-8")).hexdigest()


def clean_text(raw: Any, max_len: int = 160) -> str:
    if raw is None:
        return ""
    text = html.unescape(TAG_RE.sub(" ", str(raw)))
    # Strip ASCII control characters.
    text = "".join(ch if ord(ch) >= 0x20 else " " for ch in text)
    text = WS_RE.sub(" ", text).strip()
    if len(text) > max_len:
        text = text[: max_len - 3].rstrip() + "..."
    return text


def slugify(text: str, max_len: int = 44) -> str:
    s = text.lower()
    s = re.sub(r"^file:", "", s)
    s = re.sub(r"\.(jpe?g|png|tiff?|webp|gif)$", "", s)
    s = re.sub(r"[^a-z0-9]+", "-", s).strip("-")
    s = re.sub(r"-{2,}", "-", s)
    if len(s) > max_len:
        s = s[:max_len].rstrip("-")
    return s or "item"


def contains_forbidden(text: str) -> str | None:
    low = text.lower()
    for bad in FORBIDDEN_SUBSTRINGS:
        if bad in low:
            return bad
    return None


def normalize_wikimedia_license(short_name: str, license_code: str) -> str | None:
    """Map Wikimedia extmetadata license tags strictly to the allowed whitelist."""
    combined = f"{short_name} {license_code}".strip().lower()
    if not combined:
        return None
    # Hard reject SA, NC, ND, GFDL, and non-permissive variants first.
    for deny in ("sa", "share", "nc", "non-commercial", "noncommercial", "nd", "noderiv", "gfdl", "fal"):
        if re.search(rf"(?:^|[\s\-_/.,]){re.escape(deny)}(?:$|[\s\-_/.,0-9])", combined):
            return None
    sn = re.sub(r"[\s_]+", " ", short_name.strip().lower())
    lc = re.sub(r"[\s_]+", " ", license_code.strip().lower())

    if sn in ("cc0", "cc0 1.0", "cc0-1.0", "cc-zero") or lc in ("cc0", "cc0-1.0", "cc0 1.0"):
        return "CC0-1.0"
    if sn in ("public domain", "pd", "pd-us", "pd-old", "pd-art", "pd-self") or lc in (
        "pd",
        "public domain",
    ):
        return "Public Domain"
    if sn.startswith("pd-usgov") or "usgov" in sn or sn == "pd-nasa":
        return "US-PD"
    if sn in ("cc by 4.0", "cc-by-4.0", "cc-by 4.0") or lc in ("cc-by-4.0", "cc by 4.0"):
        return "CC-BY-4.0"
    return None


def http_get_json(url: str, headers: dict[str, str] | None = None, timeout: int = 20, retries: int = 3) -> Any:
    last_err: Exception | None = None
    for attempt in range(retries):
        req = urllib.request.Request(url, headers=headers or HTTP_HEADERS)
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                if resp.status != 200:
                    raise RuntimeError(f"HTTP {resp.status} for {url}")
                return json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as exc:
            last_err = exc
            if exc.code in (429, 500, 502, 503, 504) and attempt + 1 < retries:
                time.sleep(1.5 * (attempt + 1))
                continue
            raise
        except (urllib.error.URLError, TimeoutError, json.JSONDecodeError) as exc:
            last_err = exc
            if attempt + 1 < retries:
                time.sleep(1.0 * (attempt + 1))
                continue
            raise
    assert last_err is not None
    raise last_err


def http_get_bytes(url: str, max_bytes: int, headers: dict[str, str] | None = None, timeout: int = 25, retries: int = 2) -> bytes:
    last_err: Exception | None = None
    for attempt in range(retries):
        req = urllib.request.Request(url, headers=headers or HTTP_HEADERS)
        try:
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                if resp.status != 200:
                    raise RuntimeError(f"HTTP {resp.status} for {url}")
                cl = resp.headers.get("Content-Length")
                if cl and cl.isdigit() and int(cl) > max_bytes:
                    raise RuntimeError(f"content-length {cl} exceeds cap {max_bytes}")
                chunks: list[bytes] = []
                total = 0
                while True:
                    chunk = resp.read(65536)
                    if not chunk:
                        break
                    total += len(chunk)
                    if total > max_bytes:
                        raise RuntimeError(f"stream exceeded cap {max_bytes}")
                    chunks.append(chunk)
                return b"".join(chunks)
        except urllib.error.HTTPError as exc:
            last_err = exc
            if exc.code in (429, 500, 502, 503, 504) and attempt + 1 < retries:
                time.sleep(2.0 * (attempt + 1))
                continue
            raise
        except (urllib.error.URLError, TimeoutError) as exc:
            last_err = exc
            if attempt + 1 < retries:
                time.sleep(1.0 * (attempt + 1))
                continue
            raise
    assert last_err is not None
    raise last_err


def stream_download_and_hash(
    url: str,
    dest_path: Path,
    max_bytes: int,
    headers: dict[str, str] | None = None,
    timeout: int = 45,
) -> tuple[str, int]:
    """Stream URL bytes to dest_path, enforcing max_bytes and returning (sha256_hex, size)."""
    hasher = hashlib.sha256()
    req = urllib.request.Request(url, headers=headers or HTTP_HEADERS)
    total = 0
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        if resp.status != 200:
            raise RuntimeError(f"HTTP {resp.status}")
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


def srgb_to_linear(arr: np.ndarray) -> np.ndarray:
    """Convert float sRGB array in [0, 1] to linear RGB."""
    return np.where(arr <= 0.04045, arr / 12.92, np.power((arr + 0.055) / 1.055, 2.4))


def analyze_thumbnail(img: Image.Image) -> tuple[str, str, float, float]:
    """Return (lqip_b64, dhash64_hex, luma, mean_oklab_chroma) from 480px thumb."""
    rgb = img.convert("RGB")

    # 1. dHash (9x8 grayscale difference hash, MSB-first 64-bit hex).
    gray = rgb.convert("L").resize((9, 8), Image.Resampling.LANCZOS)
    garr = np.asarray(gray, dtype=np.int16)
    bits = 0
    for row in range(8):
        for col in range(8):
            bits = (bits << 1) | (1 if int(garr[row, col]) > int(garr[row, col + 1]) else 0)
    dhash64 = f"{bits:016x}"

    # 2. Relative luminance (sRGB linearized 0.2126R + 0.7152G + 0.0722B) & OKLab mean chroma.
    small = rgb.resize((120, 68), Image.Resampling.BILINEAR)
    srgb = np.asarray(small, dtype=np.float64) / 255.0
    lin = srgb_to_linear(srgb)
    r, g, b = lin[..., 0], lin[..., 1], lin[..., 2]
    luma_arr = 0.2126 * r + 0.7152 * g + 0.0722 * b
    luma = float(np.clip(luma_arr.mean(), 0.0, 1.0))

    # Ottosson OKLab reference transform (linear sRGB -> LMS -> cbrt -> Lab).
    l = 0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b
    m = 0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b
    s = 0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b
    l_ = np.cbrt(l)
    m_ = np.cbrt(m)
    s_ = np.cbrt(s)
    ok_a = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_
    ok_b = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_
    mean_chroma = float(np.sqrt(ok_a * ok_a + ok_b * ok_b).mean())

    # 3. LQIP base64 JPEG (strictly <= 512 chars, no data: prefix).
    lqip_b64 = ""
    for size in ((32, 18), (28, 16), (24, 14), (20, 12)):
        tiny = rgb.resize(size, Image.Resampling.LANCZOS)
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

    return lqip_b64, dhash64, luma, mean_chroma


def hamming_distance(hex_a: str, hex_b: str) -> int:
    return bin(int(hex_a, 16) ^ int(hex_b, 16)).count("1")


def pick_fx(collection: str, idx: int) -> str:
    cycle = COLLECTION_FX_CYCLE[collection]
    return cycle[idx % len(cycle)]


class CuratorState:
    def __init__(self, tmp_dir: Path) -> None:
        self.tmp_dir = tmp_dir
        self.entries: list[dict[str, Any]] = []
        self.seen_ids: set[str] = set()
        self.seen_sha256: set[str] = set()
        self.seen_dhash: list[str] = []
        self.seen_urls: set[str] = set()
        self.counts: dict[str, int] = {c: 0 for c in COLLECTIONS}

    def unique_id(self, candidate: str) -> str:
        base = slugify(candidate, max_len=52)
        cid = base
        suffix = 2
        while cid in self.seen_ids:
            cid = f"{base[:48]}-{suffix}"
            suffix += 1
        return cid

    def try_accept(
        self,
        *,
        entry_id: str,
        title: str,
        source: str,
        collection: str,
        kind: str,
        master_url: str,
        thumb_480_url: str,
        license_tag: str,
        attribution: str,
        headers: dict[str, str] | None = None,
    ) -> bool:
        if license_tag not in ALLOWED_LICENSES:
            print(f"  [skip] license={license_tag!r} {entry_id}")
            return False
        if not (master_url.startswith("https://") and thumb_480_url.startswith("https://")):
            print(f"  [skip] non-https URL {entry_id}")
            return False
        if master_url in self.seen_urls:
            return False
        for field in (master_url, thumb_480_url, source, attribution, title):
            bad = contains_forbidden(field)
            if bad:
                print(f"  [skip] forbidden={bad} {entry_id}")
                return False

        # 1. Fetch & analyze 480px thumbnail first (fast rejection on chroma / dHash).
        try:
            thumb_bytes = http_get_bytes(thumb_480_url, max_bytes=4 * 1024 * 1024, headers=headers)
            with Image.open(io.BytesIO(thumb_bytes)) as timg:
                timg.load()
                lqip_b64, dhash64, luma, mean_chroma = analyze_thumbnail(timg)
        except Exception as exc:
            print(f"  [skip] thumb error ({exc}) {entry_id}")
            return False

        if not (MIN_CHROMA <= mean_chroma <= MAX_CHROMA):
            print(f"  [skip] chroma={mean_chroma:.4f} out of [{MIN_CHROMA}, {MAX_CHROMA}] {entry_id}")
            return False

        for existing_dh in self.seen_dhash:
            dist = hamming_distance(dhash64, existing_dh)
            if dist <= DEDUP_MAX_HAMMING:
                print(f"  [skip] dhash dup (dist={dist}) {entry_id}")
                return False

        # 2. Stream master URL into temp file, compute exact SHA-256 and decode dimensions.
        tmp_file = self.tmp_dir / "master.bin"
        try:
            sha256_hex, size_bytes = stream_download_and_hash(
                master_url,
                tmp_file,
                max_bytes=MAX_MASTER_BYTES,
                headers=headers,
            )
            if sha256_hex in self.seen_sha256:
                print(f"  [skip] sha256 dup {entry_id}")
                return False
            with Image.open(tmp_file) as mimg:
                width, height = mimg.size
                # Verify master header and decode integrity.
                fmt = (mimg.format or "").upper()
                if fmt not in ("JPEG", "PNG"):
                    print(f"  [skip] master format={fmt} {entry_id}")
                    return False
        except (Exception, UnidentifiedImageError) as exc:
            print(f"  [skip] master error ({exc}) {entry_id}")
            return False
        finally:
            if tmp_file.exists():
                tmp_file.unlink()

        if width < MIN_WIDTH or height < MIN_HEIGHT:
            print(f"  [skip] dims={width}x{height} < {MIN_WIDTH}x{MIN_HEIGHT} {entry_id}")
            return False

        cid = self.unique_id(entry_id)
        luma_rounded = float(f"{luma:.4f}")
        fx = pick_fx(collection, self.counts[collection])
        entry = {
            "id": cid,
            "title": clean_text(title, 120) or cid,
            "source": clean_text(source, 80),
            "collection": collection,
            "kind": kind,
            "master_url": master_url,
            "thumb_480_url": thumb_480_url,
            "lqip_b64": lqip_b64,
            "sha256": sha256_hex,
            "dhash64": dhash64,
            "width": int(width),
            "height": int(height),
            "luma": luma_rounded,
            "license": license_tag,
            "attribution": clean_text(attribution, 180) or clean_text(source, 80),
            "default_fx": fx,
        }
        self.entries.append(entry)
        self.seen_ids.add(cid)
        self.seen_sha256.add(sha256_hex)
        self.seen_dhash.append(dhash64)
        self.seen_urls.add(master_url)
        self.counts[collection] += 1
        print(
            f"  [OK] {collection} ({self.counts[collection]}/{TARGET_PER_COLLECTION}) "
            f"{cid} {width}x{height} {size_bytes/1048576:.1f}MiB luma={luma_rounded:.4f} "
            f"C={mean_chroma:.4f} fx={fx}"
        )
        return True


def collect_nasa(state: CuratorState, collection: str, queries: tuple[str, ...], target: int) -> None:
    print(f"\n=== NASA -> {collection} (target {target}) ===")
    seen_nasa: set[str] = set()
    for query in queries:
        if state.counts[collection] >= target:
            break
        q = urllib.parse.urlencode({"q": query, "media_type": "image", "page_size": "25"})
        search_url = f"https://images-api.nasa.gov/search?{q}"
        try:
            data = http_get_json(search_url)
        except Exception as exc:
            print(f"  [warn] NASA search failed ({query}): {exc}")
            continue
        items = data.get("collection", {}).get("items", [])
        for item in items:
            if state.counts[collection] >= target:
                break
            meta_list = item.get("data") or []
            if not meta_list:
                continue
            meta = meta_list[0]
            nasa_id = str(meta.get("nasa_id") or "").strip()
            if not nasa_id or nasa_id in seen_nasa:
                continue
            seen_nasa.add(nasa_id)
            title = clean_text(meta.get("title") or nasa_id, 120)
            center = clean_text(meta.get("center") or "NASA", 40)
            photographer = clean_text(meta.get("photographer") or meta.get("secondary_creator") or "", 60)
            attribution = f"{photographer}, {center} (US Public Domain)" if photographer else f"{center} / NASA (US Public Domain)"

            # Fetch collection.json to discover ~orig / ~large / ~thumb JPEG URLs.
            col_url = f"https://images-assets.nasa.gov/image/{urllib.parse.quote(nasa_id, safe='')}/collection.json"
            try:
                assets = http_get_json(col_url, timeout=15)
            except Exception as exc:
                print(f"  [skip] NASA collection.json ({nasa_id}): {exc}")
                continue
            if not isinstance(assets, list):
                continue

            jpg_urls = [u for u in assets if isinstance(u, str) and u.lower().endswith((".jpg", ".jpeg"))]
            if not jpg_urls:
                continue

            def to_https(u: str) -> str:
                return "https://" + u[len("http://") :] if u.startswith("http://") else u

            orig = next((to_https(u) for u in jpg_urls if "~orig." in u.lower()), None)
            large = next((to_https(u) for u in jpg_urls if "~large." in u.lower()), None)
            thumb = next((to_https(u) for u in jpg_urls if "~thumb." in u.lower()), None)
            medium = next((to_https(u) for u in jpg_urls if "~medium." in u.lower()), None)
            thumb_url = thumb or medium
            master_candidates = [u for u in (orig, large) if u]
            if not thumb_url or not master_candidates:
                continue

            for m_url in master_candidates:
                # Skip URLs with spaces or unexpected characters.
                parsed = urllib.parse.urlparse(m_url)
                safe_master = urllib.parse.urlunparse(
                    parsed._replace(path=urllib.parse.quote(urllib.parse.unquote(parsed.path), safe="/~.-_"))
                )
                tparsed = urllib.parse.urlparse(thumb_url)
                safe_thumb = urllib.parse.urlunparse(
                    tparsed._replace(path=urllib.parse.quote(urllib.parse.unquote(tparsed.path), safe="/~.-_"))
                )
                # Prefer ~orig, fall back to ~large if ~orig 403s or fails size/dims.
                if state.try_accept(
                    entry_id=f"nasa-{slugify(nasa_id, 42)}",
                    title=title,
                    source="NASA Image and Video Library",
                    collection=collection,
                    kind="image",
                    master_url=safe_master,
                    thumb_480_url=safe_thumb,
                    license_tag="US-PD",
                    attribution=attribution,
                ):
                    break


def collect_met(state: CuratorState, target: int) -> None:
    print(f"\n=== The Met Open Access -> Museum CC0 (target {target}) ===")
    for oid in MET_SEED_IDS:
        if state.counts["Museum CC0"] >= target:
            break
        api_url = f"https://collectionapi.metmuseum.org/public/collection/v1/objects/{oid}"
        try:
            obj = http_get_json(api_url, timeout=15)
        except Exception as exc:
            print(f"  [skip] Met API {oid}: {exc}")
            continue
        if not obj.get("isPublicDomain"):
            continue
        master = str(obj.get("primaryImage") or "").strip()
        thumb = str(obj.get("primaryImageSmall") or "").strip()
        if not master or not thumb:
            continue
        title = clean_text(obj.get("title") or f"Object {oid}", 120)
        artist = clean_text(obj.get("artistDisplayName") or "Unknown Artist", 60)
        date = clean_text(obj.get("objectDate") or "", 30)
        parts = [p for p in (artist, date, "The Metropolitan Museum of Art (CC0)") if p]
        attribution = ", ".join(parts)
        state.try_accept(
            entry_id=f"met-{oid}-{slugify(title, 34)}",
            title=title,
            source="The Met Open Access",
            collection="Museum CC0",
            kind="image",
            master_url=master,
            thumb_480_url=thumb,
            license_tag="CC0-1.0",
            attribution=attribution,
        )
        time.sleep(0.15)


def collect_aic(state: CuratorState, target: int) -> None:
    if state.counts["Museum CC0"] >= target:
        return
    print(f"\n=== Art Institute of Chicago IIIF -> Museum CC0 (target {target}) ===")
    for aid in AIC_SEED_IDS:
        if state.counts["Museum CC0"] >= target:
            break
        api_url = (
            f"https://api.artic.edu/api/v1/artworks/{aid}"
            "?fields=id,title,artist_title,image_id,is_public_domain,date_display"
        )
        try:
            payload = http_get_json(api_url, headers=AIC_HEADERS, timeout=15)
            data = payload.get("data") or {}
            if not data.get("is_public_domain") or not data.get("image_id"):
                continue
            image_id = data["image_id"]
            info = http_get_json(
                f"https://www.artic.edu/iiif/2/{image_id}/info.json",
                headers=AIC_HEADERS,
                timeout=15,
            )
            sizes = [
                s for s in (info.get("sizes") or []) if s.get("width", 0) >= MIN_WIDTH and s.get("height", 0) >= MIN_HEIGHT
            ]
            if not sizes:
                continue
            # Pick smallest size that still satisfies >= 3840x2160.
            pick = min(sizes, key=lambda s: s["width"] * s["height"])
            master_url = f"https://www.artic.edu/iiif/2/{image_id}/full/{pick['width']},/0/default.jpg"
            thumb_url = f"https://www.artic.edu/iiif/2/{image_id}/full/480,/0/default.jpg"
            title = clean_text(data.get("title") or f"Artwork {aid}", 120)
            artist = clean_text(data.get("artist_title") or "Unknown Artist", 60)
            date = clean_text(data.get("date_display") or "", 30)
            attribution = ", ".join(p for p in (artist, date, "Art Institute of Chicago (CC0)") if p)
            state.try_accept(
                entry_id=f"aic-{aid}-{slugify(title, 34)}",
                title=title,
                source="Art Institute of Chicago IIIF",
                collection="Museum CC0",
                kind="image",
                master_url=master_url,
                thumb_480_url=thumb_url,
                license_tag="CC0-1.0",
                attribution=attribution,
                headers=AIC_HEADERS,
            )
        except Exception as exc:
            print(f"  [skip] AIC {aid}: {exc}")


def collect_wikimedia(state: CuratorState, collection: str, categories: tuple[str, ...], target: int) -> None:
    print(f"\n=== Wikimedia Commons -> {collection} (target {target}) ===")
    seen_titles: set[str] = set()
    for category in categories:
        if state.counts[collection] >= target:
            break
        q = urllib.parse.urlencode(
            {
                "action": "query",
                "format": "json",
                "generator": "categorymembers",
                "gcmtitle": category,
                "gcmtype": "file",
                "gcmlimit": "50",
                "prop": "imageinfo",
                "iiprop": "url|size|extmetadata|mime",
                "iiurlwidth": "480",
            }
        )
        api_url = f"https://commons.wikimedia.org/w/api.php?{q}"
        try:
            data = http_get_json(api_url, timeout=20)
        except Exception as exc:
            print(f"  [warn] Wikimedia category failed ({category}): {exc}")
            time.sleep(1.0)
            continue
        pages = data.get("query", {}).get("pages", {}) or {}
        if not pages:
            continue
        # Deterministic ordering by title.
        for page in sorted(pages.values(), key=lambda p: p.get("title", "")):
            if state.counts[collection] >= target:
                break
            ptitle = str(page.get("title") or "")
            if not ptitle or ptitle in seen_titles:
                continue
            seen_titles.add(ptitle)
            ii_list = page.get("imageinfo") or []
            if not ii_list:
                continue
            ii = ii_list[0]
            mime = str(ii.get("mime") or "").lower()
            if mime not in ("image/jpeg", "image/png"):
                continue
            w = int(ii.get("width") or 0)
            h = int(ii.get("height") or 0)
            sz = int(ii.get("size") or 0)
            # Prefer landscape wallpaper framing and enforce resolution + byte ceiling.
            if w < MIN_WIDTH or h < MIN_HEIGHT or w < h:
                continue
            if sz <= 0 or sz > PREFILTER_MAX_BYTES:
                continue
            ext = ii.get("extmetadata") or {}
            short_name = clean_text((ext.get("LicenseShortName") or {}).get("value", ""), 80)
            lic_code = clean_text((ext.get("License") or {}).get("value", ""), 80)
            lic_tag = normalize_wikimedia_license(short_name, lic_code)
            if not lic_tag:
                continue
            master_url = str(ii.get("url") or "").strip()
            thumb_url = str(ii.get("thumburl") or "").strip()
            if not master_url or not thumb_url:
                continue
            artist = clean_text((ext.get("Artist") or {}).get("value", ""), 70)
            nice_title = clean_text(re.sub(r"^File:", "", re.sub(r"\.[^.]+$", "", ptitle)).replace("_", " "), 120)
            attribution = (
                f"{artist}, Wikimedia Commons ({lic_tag})"
                if artist
                else f"Wikimedia Commons ({lic_tag})"
            )
            ok = state.try_accept(
                entry_id=f"wm-{slugify(ptitle, 44)}",
                title=nice_title,
                source="Wikimedia Commons",
                collection=collection,
                kind="image",
                master_url=master_url,
                thumb_480_url=thumb_url,
                license_tag=lic_tag,
                attribution=attribution,
            )
            time.sleep(0.35 if ok else 0.15)


def write_index(entries: list[dict[str, Any]], index_path: Path, generated_at: str) -> None:
    ordered = sorted(entries, key=lambda e: e["id"])
    digest = compute_canonical_digest(ordered)
    doc = {
        "schema": SCHEMA,
        "revision": REVISION,
        "generated_at": generated_at,
        "signature": {
            "alg": SIGNATURE_ALG,
            "key_id": SIGNATURE_KEY_ID,
            "value_hex": digest,
        },
        "entries": ordered,
    }
    index_path.parent.mkdir(parents=True, exist_ok=True)
    # Compact-ish readable JSON while keeping file size strictly <= 300 KB.
    raw = json.dumps(doc, ensure_ascii=False, indent=2) + "\n"
    raw_bytes = raw.encode("utf-8")
    if len(raw_bytes) > MAX_INDEX_BYTES:
        raw = json.dumps(doc, ensure_ascii=False, separators=(",", ":")) + "\n"
        raw_bytes = raw.encode("utf-8")
    if len(raw_bytes) > MAX_INDEX_BYTES:
        raise RuntimeError(f"index size {len(raw_bytes)} exceeds ceiling {MAX_INDEX_BYTES}")
    index_path.write_bytes(raw_bytes)
    print(f"\nWrote {index_path} ({len(raw_bytes)} bytes, {len(ordered)} entries, sha256-digest={digest})")


CATALOG_HOSTS = frozenset({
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
})
BUILTIN_ID_RE = re.compile(r"^builtin://[A-Za-z0-9_-]{1,96}$")


def catalog_url_host_ok(url: str, allow_builtin: bool) -> bool:
    """Mirror Rust crate::url::is_catalog_url / is_catalog_asset_url host policy."""
    if not isinstance(url, str) or len(url) > 2048:
        return False
    if any(ord(c) < 0x20 or ord(c) == 0x7F or c in ' \\"<>' for c in url):
        return False
    if allow_builtin and BUILTIN_ID_RE.match(url):
        return True
    if not url.startswith("https://"):
        return False
    parsed = urllib.parse.urlparse(url)
    host = (parsed.hostname or "").lower()
    if not host or "@" in (parsed.netloc or ""):
        return False
    if parsed.netloc.endswith(":443") is False and ":" in parsed.netloc:
        return False
    if host not in CATALOG_HOSTS:
        return False
    path = parsed.path or ""
    if "/../" in path or path.endswith("/..") or "%2e%2e" in url.lower():
        return False
    return True


def clean_field_ok(value: Any, max_len: int, allow_empty: bool = False) -> bool:
    if not isinstance(value, str):
        return False
    if not allow_empty and not value.strip():
        return False
    if len(value.encode("utf-8")) > max_len:
        return False
    return not any(ord(c) < 0x20 or ord(c) == 0x7F for c in value)


def verify_index(index_path: Path) -> int:
    errors: list[str] = []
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

    try:
        doc = json.loads(raw_text)
    except json.JSONDecodeError as exc:
        print(f"FAIL: invalid JSON: {exc}", file=sys.stderr)
        return 1

    if doc.get("schema") != SCHEMA:
        errors.append(f"unexpected schema: {doc.get('schema')!r}")
    if not isinstance(doc.get("revision"), int) or doc["revision"] < 1:
        errors.append(f"invalid revision: {doc.get('revision')!r}")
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

        col = entry["collection"]
        if col not in counts:
            errors.append(f"{eid}: invalid collection {col!r}")
        else:
            counts[col] += 1

        kind = entry["kind"]
        if kind not in ALLOWED_KINDS:
            errors.append(f"{eid}: invalid kind {kind!r}")

        for text_key, max_len in (("title", 200), ("source", 160), ("attribution", 512)):
            if not clean_field_ok(entry[text_key], max_len):
                errors.append(f"{eid}: invalid {text_key} (empty, too long, or control chars)")
        if not catalog_url_host_ok(entry["master_url"], allow_builtin=(kind == "shader")):
            errors.append(f"{eid}: master_url host/scheme not on the catalog allowlist")
        if not catalog_url_host_ok(entry["thumb_480_url"], allow_builtin=False):
            errors.append(f"{eid}: thumb_480_url host/scheme not on the catalog allowlist")

        lqip = entry["lqip_b64"]
        if not isinstance(lqip, str) or not lqip:
            errors.append(f"{eid}: empty lqip_b64")
        elif lqip.startswith("data:"):
            errors.append(f"{eid}: lqip_b64 must not have data: prefix")
        elif len(lqip) > MAX_LQIP_B64_LEN:
            errors.append(f"{eid}: lqip_b64 length {len(lqip)} > {MAX_LQIP_B64_LEN}")
        else:
            try:
                decoded = base64.b64decode(lqip, validate=True)
                if not decoded.startswith(b"\xff\xd8"):
                    errors.append(f"{eid}: lqip_b64 is not JPEG data")
            except Exception as exc:
                errors.append(f"{eid}: invalid base64 lqip_b64 ({exc})")

        sha = entry["sha256"]
        if not isinstance(sha, str) or not HEX64_RE.match(sha):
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
        elif kind in ("image", "video") and (w < MIN_WIDTH or h < MIN_HEIGHT):
            errors.append(f"{eid}: dimensions {w}x{h} < {MIN_WIDTH}x{MIN_HEIGHT}")

        luma = entry["luma"]
        if not isinstance(luma, (int, float)) or isinstance(luma, bool) or not (0.0 <= float(luma) <= 1.0):
            errors.append(f"{eid}: invalid luma {luma!r}")

        lic = entry["license"]
        if lic not in ALLOWED_LICENSES:
            errors.append(f"{eid}: disallowed license {lic!r}")

        fx = entry["default_fx"]
        if fx not in ALLOWED_FX:
            errors.append(f"{eid}: invalid default_fx {fx!r}")

    for col in COLLECTIONS:
        if counts[col] < MIN_PER_COLLECTION:
            errors.append(f"collection {col!r} has {counts[col]} entries (< {MIN_PER_COLLECTION})")

    # Verify entries are sorted ascending by id and digest matches.
    ids = [e["id"] for e in entries if isinstance(e, dict) and "id" in e]
    if ids != sorted(ids):
        errors.append("entries are not sorted ascending by id")

    if isinstance(sig, dict) and entries and not any("missing keys" in er for er in errors):
        expected = compute_canonical_digest(entries)
        actual = sig.get("value_hex")
        if actual != expected:
            errors.append(f"signature mismatch: got {actual!r}, expected {expected!r}")

    print(f"Verified {index_path}: {len(entries)} entries, {len(raw_bytes)} bytes")
    for col in COLLECTIONS:
        print(f"  {col}: {counts[col]}")

    if errors:
        print(f"\nFAIL ({len(errors)} error(s)):", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(f"PASS: schema={SCHEMA}, digest={sig['value_hex']}, size={len(raw_bytes)}/{MAX_INDEX_BYTES} bytes")
    return 0


def run_refresh(index_path: Path, generated_at: str) -> int:
    with tempfile.TemporaryDirectory(prefix="bp-catalog-") as tmp:
        state = CuratorState(Path(tmp))
        # 1. Orbital 8K (NASA US-PD)
        collect_nasa(state, "Orbital 8K", NASA_ORBITAL_QUERIES, TARGET_PER_COLLECTION)
        # 2. Museum CC0 (The Met Open Access + optional AIC IIIF)
        collect_met(state, TARGET_PER_COLLECTION)
        collect_aic(state, TARGET_PER_COLLECTION)
        # 3. Swiss Concrete (Wikimedia Commons strict whitelist)
        collect_wikimedia(state, "Swiss Concrete", WM_CATEGORY_SOURCES["Swiss Concrete"], TARGET_PER_COLLECTION)
        # 4. Alpine Mist (Wikimedia Commons strict whitelist)
        collect_wikimedia(state, "Alpine Mist", WM_CATEGORY_SOURCES["Alpine Mist"], TARGET_PER_COLLECTION)
        # 5. Kinetic Silk (NASA aurora/clouds + Wikimedia Commons strict whitelist)
        collect_nasa(state, "Kinetic Silk", NASA_KINETIC_QUERIES, 4)
        collect_wikimedia(state, "Kinetic Silk", WM_CATEGORY_SOURCES["Kinetic Silk"], TARGET_PER_COLLECTION)

        print("\n=== Collection Summary ===")
        for col in COLLECTIONS:
            print(f"  {col}: {state.counts[col]}")
        print(f"  TOTAL: {len(state.entries)}")

        short = [c for c in COLLECTIONS if state.counts[c] < MIN_PER_COLLECTION]
        if short or len(state.entries) < MIN_TOTAL_ENTRIES:
            print(f"FAIL: insufficient entries (short collections: {short}, total={len(state.entries)})", file=sys.stderr)
            return 1

        write_index(state.entries, index_path, generated_at)

    return verify_index(index_path)


# =============================================================================
# Catalog v2 (rastra.catalog.v2) — ADR-0009
# =============================================================================

V2_SCHEMA = "rastra.catalog.v2"
V2_REVISION = 1
V2_SIGNATURE_KEY_ID = "catalog-v2"
V2_MAX_ENTRIES = 10_000
V2_MAX_INDEX_LZ4_BYTES = 2 * 1024 * 1024
V2_MAX_INDEX_RAW_BYTES = 8 * 1024 * 1024
V2_MAX_DETAILS_LZ4_BYTES = 4 * 1024 * 1024
V2_MAX_DETAILS_RAW_BYTES = 8 * 1024 * 1024
V2_MAX_MANIFEST_BYTES = 256 * 1024
V2_SHARD_COUNT = 8
V2_MIN_WIDTH = 1920
V2_MIN_HEIGHT = 1080
V2_MAX_DIM = 32768
V2_MASTER_MAX_BYTES = 32 * 1024 * 1024
V2_THUMB_MAX_BYTES = 4 * 1024 * 1024
V2_DEDUP_MAX_HAMMING = 6
V2_TARGET_ENTRIES = 6000
V2_DEFAULT_DIR = REPO_ROOT / "catalog" / "v2"
V2_INDEX_MAGIC = b"RSTRC2IX"
V2_DETAILS_MAGIC = b"RSTRC2DT"
V2_INDEX_HEADER_SIZE = 32
V2_INDEX_RECORD_SIZE = 42
V2_DETAILS_HEADER_SIZE = 32
V2_DETAILS_RECORD_SIZE = 68
V2_MAX_TAGS_PER_ENTRY = 4

V2_SOURCES = (
    "Wikimedia Commons",
    "Cleveland Museum of Art",
    "National Gallery of Art",
    "Statens Museum for Kunst (SMK)",
    "Wellcome Collection",
    "Art Institute of Chicago IIIF",
    "ESA/Hubble",
    "NASA Image and Video Library",
    "The Met Open Access",
)

V2_LICENSE_URLS = {
    "CC0-1.0": "https://creativecommons.org/publicdomain/zero/1.0/",
    "Public Domain": "https://creativecommons.org/publicdomain/mark/1.0/",
    "CC-BY-4.0": "https://creativecommons.org/licenses/by/4.0/",
    "US-PD": "https://www.nasa.gov/nasa-brand-center/images-and-media/",
}

V2_EXTRA_HOSTS = (
    "images2.metmuseum.org",
    "openaccess-cdn.clevelandart.org",
    "api.nga.gov",
    "iip.smk.dk",
    "iiif.wellcomecollection.org",
)
V2_ALLOWED_HOSTS = CATALOG_HOSTS | frozenset(V2_EXTRA_HOSTS)

V2_FX_CYCLE = ("none", "ascii", "halftone", "dither", "crt", "grain", "chromatic", "bloom", "braille")

V2_ASPECT_NAMES = {0: "16:9", 1: "16:10", 2: "21:9"}
V2_ASPECT_CODES = {"16:9": 0, "16:10": 1, "21:9": 2}


def v2_aspect_code(w: int, h: int) -> int | None:
    """Exact integer aspect bucket matching crates/bp-catalog/src/index_v2.rs."""
    if not w or not h or w < h:
        return None
    if abs(9 * w - 16 * h) * 100 <= 16 * h:
        return 0
    if abs(10 * w - 16 * h) * 100 <= 16 * h:
        return 1
    if abs(9 * w - 21 * h) * 100 <= 21 * h * 3:
        return 2
    return None


def v2_aspect_code_float(ratio: float | None) -> int | None:
    """Float pre-filter with the same ADR tolerances (final check uses real master dims)."""
    if not isinstance(ratio, (int, float)) or ratio <= 1.0:
        return None
    if abs(ratio - 16 / 9) <= (16 / 9) * 0.01:
        return 0
    if abs(ratio - 16 / 10) <= (16 / 10) * 0.01:
        return 1
    if abs(ratio - 21 / 9) <= (21 / 9) * 0.03:
        return 2
    return None


def v2_resolution_tier(w: int, h: int) -> str | None:
    if w >= 3840 and h >= 2160:
        return "4K+"
    if w >= 2560 and h >= 1440:
        return "2K+"
    if w >= 1920 and h >= 1080:
        return "1080p+"
    return None


def v2_truncate_bytes(text: str, max_bytes: int) -> str:
    """Trim text so its UTF-8 encoding fits max_bytes (never splits a character)."""
    encoded = text.encode("utf-8")
    if len(encoded) <= max_bytes:
        return text
    cut = encoded[: max_bytes - 3].decode("utf-8", errors="ignore").rstrip()
    return cut + "..."


def v2_clean(raw: Any, max_len: int = 160) -> str:
    return v2_truncate_bytes(clean_text(raw, max_len), max_len)


def v2_url_host_ok(url: str) -> bool:
    if not isinstance(url, str) or len(url) > 2048:
        return False
    if any(ord(c) < 0x20 or ord(c) == 0x7F or c in ' \\"<>' for c in url):
        return False
    if not url.startswith("https://"):
        return False
    parsed = urllib.parse.urlparse(url)
    host = (parsed.hostname or "").lower()
    if not host or "@" in (parsed.netloc or ""):
        return False
    if ":" in parsed.netloc and not parsed.netloc.endswith(":443"):
        return False
    if host not in V2_ALLOWED_HOSTS:
        return False
    path = parsed.path or ""
    if "/../" in path or path.endswith("/..") or "%2e%2e" in url.lower():
        return False
    return True


# ---- LZ4 block format (pure Python, compatible with lz4_flex::block::decompress_into) ----

def lz4_block_compress(src: bytes) -> bytes:
    """Greedy LZ4 block compressor (last 5 bytes literals, last match >= 12 bytes before end)."""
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
    # Last literals sequence (token high nibble only).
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
    out = bytearray()
    i = 0
    n = len(data)
    while i < n:
        token = data[i]
        i += 1
        lit_len = token >> 4
        if lit_len == 15:
            while True:
                b = data[i]
                i += 1
                lit_len += b
                if b != 255:
                    break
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
                b = data[i]
                i += 1
                ml += b
                if b != 255:
                    break
        ml += 4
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


# ---- Binary encoders matching crates/bp-catalog/src/v2_codec.rs ----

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
    out.extend(struct.pack("<HHIHHHHI", 1, 0, len(entries), shard_count, len(tags), len(licenses), len(sources), len(blob)))
    out.extend(struct.pack("<I", 0))  # reserved u32 -> header 32 bytes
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
        out.extend(bytes([r & 0xFF, g & 0xFF, b & 0xFF, int(e["aspect"]), src_id[e["source"]], lic_id[e["license"]], tag_count, 0]))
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
    for (m, t, a, l, sha, dhash, fx) in recs:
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


# ---- Thumbnail analysis, filters, dedup ----

def v2_analyze_thumb(img: Image.Image) -> dict[str, Any]:
    """Fast thumbnail metrics: dHash, luma, dominant color, sharpness, chroma, text-scan score."""
    rgb = img.convert("RGB")
    gray = rgb.convert("L")
    garr = np.asarray(gray.resize((9, 8), Image.Resampling.LANCZOS), dtype=np.int16)
    bits = 0
    for row in range(8):
        for col in range(8):
            bits = (bits << 1) | (1 if int(garr[row, col]) > int(garr[row, col + 1]) else 0)
    small = rgb.resize((160, 90), Image.Resampling.BILINEAR)
    srgb = np.asarray(small, dtype=np.float64) / 255.0
    lin = srgb_to_linear(srgb)
    r, g, b = lin[..., 0], lin[..., 1], lin[..., 2]
    luma = float(np.clip((0.2126 * r + 0.7152 * g + 0.0722 * b).mean(), 0.0, 1.0))
    color = [int(round(float(c) * 255.0)) for c in (srgb[..., 0].mean(), srgb[..., 1].mean(), srgb[..., 2].mean())]
    gs = np.asarray(gray.resize((128, 72), Image.Resampling.BILINEAR), dtype=np.float64)
    lap = gs[1:-1, 1:-1] * 4.0 - gs[:-2, 1:-1] - gs[2:, 1:-1] - gs[1:-1, :-2] - gs[1:-1, 2:]
    sharpness = float(lap.var())
    gx = np.abs(np.diff(gs, axis=1))
    gy = np.abs(np.diff(gs, axis=0))
    edge_density = float(((gx[:-1, :] > 40.0) | (gy[:, :-1] > 40.0)).mean())
    # OKLab mean chroma for the low-chroma document heuristic.
    l_ = np.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
    m_ = np.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
    s_ = np.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
    ok_a = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_
    ok_b = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_
    chroma = float(np.sqrt(ok_a * ok_a + ok_b * ok_b).mean())
    return {
        "dhash64": bits,
        "luma": luma,
        "color": color,
        "sharpness": sharpness,
        "chroma": chroma,
        "edge_density": edge_density,
    }


def v2_thumb_passes(metrics: dict[str, Any]) -> tuple[bool, str]:
    """Fast sharpness + text-scan/document filter on the 480px thumbnail."""
    if metrics["sharpness"] < 18.0:
        return False, "blurry"
    # Scanned text pages / whiteboards: bright, near-grayscale, dense hard edges.
    if metrics["luma"] > 0.72 and metrics["chroma"] < 0.03 and metrics["edge_density"] > 0.28:
        return False, "text_scan"
    if metrics["edge_density"] > 0.62:
        return False, "noisy"
    return True, ""


def v2_hamming(a: int, b: int) -> int:
    return bin(a ^ b).count("1")


V2_PACE_LOCK = threading.Lock()
V2_PACE_STATE: dict[str, float] = {}
V2_WM_HOSTS = ("thumb.wikimedia.org", "upload.wikimedia.org", "commons.wikimedia.org")


def v2_pace(url: str) -> None:
    """Per-host pacing: Wikimedia API <= 4 req/s, thumbnail CDN <= 12 req/s."""
    host = (urllib.parse.urlparse(url).hostname or "").lower()
    if host not in V2_WM_HOSTS:
        return
    interval = 0.25 if host == "commons.wikimedia.org" else 0.08
    with V2_PACE_LOCK:
        last = V2_PACE_STATE.get(host, 0.0)
        wait = last + interval - time.time()
        if wait > 0:
            time.sleep(wait)
        V2_PACE_STATE[host] = time.time()


def v2_http_get_bytes(url: str, max_bytes: int, headers: dict[str, str] | None = None, timeout: int = 25, retries: int = 4) -> bytes:
    last_err: Exception | None = None
    for attempt in range(retries):
        try:
            v2_pace(url)
            req = urllib.request.Request(url, headers=headers or HTTP_HEADERS)
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                if resp.status != 200:
                    raise RuntimeError(f"HTTP {resp.status} for {url}")
                cl = resp.headers.get("Content-Length")
                if cl and cl.isdigit() and int(cl) > max_bytes:
                    raise RuntimeError(f"content-length {cl} exceeds cap {max_bytes}")
                chunks: list[bytes] = []
                total = 0
                while True:
                    chunk = resp.read(65536)
                    if not chunk:
                        break
                    total += len(chunk)
                    if total > max_bytes:
                        raise RuntimeError(f"stream exceeded cap {max_bytes}")
                    chunks.append(chunk)
                return b"".join(chunks)
        except urllib.error.HTTPError as exc:
            last_err = exc
            if exc.code in (429, 500, 502, 503, 504) and attempt + 1 < retries:
                time.sleep((2.5 if exc.code == 429 else 1.2) * (attempt + 1))
                continue
            raise
        except (urllib.error.URLError, TimeoutError, RuntimeError) as exc:
            last_err = exc
            if attempt + 1 < retries:
                time.sleep(0.9 * (attempt + 1))
                continue
            raise
    assert last_err is not None
    raise last_err


def v2_download_master(url: str, dest: Path, max_bytes: int, headers: dict[str, str] | None = None, timeout: int = 40, retries: int = 4) -> tuple[str, int]:
    last_err: Exception | None = None
    for attempt in range(retries):
        hasher = hashlib.sha256()
        try:
            v2_pace(url)
            req = urllib.request.Request(url, headers=headers or HTTP_HEADERS)
            total = 0
            with urllib.request.urlopen(req, timeout=timeout) as resp:
                if resp.status != 200:
                    raise RuntimeError(f"HTTP {resp.status} for {url}")
                cl = resp.headers.get("Content-Length")
                if cl and cl.isdigit() and int(cl) > max_bytes:
                    raise RuntimeError(f"content-length {cl} exceeds cap {max_bytes}")
                with dest.open("wb") as fh:
                    while True:
                        chunk = resp.read(131072)
                        if not chunk:
                            break
                        total += len(chunk)
                        if total > max_bytes:
                            raise RuntimeError(f"size exceeds cap {max_bytes}")
                        hasher.update(chunk)
                        fh.write(chunk)
            return hasher.hexdigest(), total
        except urllib.error.HTTPError as exc:
            last_err = exc
            if dest.exists():
                dest.unlink()
            if exc.code in (429, 500, 502, 503, 504) and attempt + 1 < retries:
                time.sleep((2.5 if exc.code == 429 else 1.2) * (attempt + 1))
                continue
            raise
        except (urllib.error.URLError, TimeoutError, RuntimeError) as exc:
            last_err = exc
            if dest.exists():
                dest.unlink()
            if attempt + 1 < retries:
                time.sleep(0.9 * (attempt + 1))
                continue
            raise
    assert last_err is not None
    raise last_err


def v2_tags_for(source_tag: str, title: str, extra: list[str] | None = None) -> list[str]:
    tags = [source_tag]
    low = f"{title} {' '.join(extra or [])}".lower()
    keywords = (
        ("space", ("nebula", "galaxy", "hubble", "webb", "space", "planet", "saturn", "jupiter", "mars", "moon", "star", "cosmos", "aurora")),
        ("landscape", ("landscape", "mountain", "valley", "river", "lake", "forest", "tree", "field", "seascape", "coast", "view", "harbor", "harbour")),
        ("architecture", ("architecture", "church", "cathedral", "bridge", "castle", "palace", "building", "tower", "city", "street", "house")),
        ("painting", ("painting", "oil on canvas", "portrait", "canvas", "tempera", "fresco")),
        ("photography", ("photograph", "daguerreotype", "gelatin silver", "albumen")),
        ("ocean", ("ocean", "sea", "wave", "water", "ship", "boat", "marine")),
        ("abstract", ("abstract", "pattern", "geometric", "texture", "design")),
        ("night", ("night", "moonlight", "dark", "dusk", "evening")),
    )
    for tag, words in keywords:
        if any(w in low for w in words) and tag not in tags:
            tags.append(tag)
        if len(tags) >= V2_MAX_TAGS_PER_ENTRY:
            break
    return tags[:V2_MAX_TAGS_PER_ENTRY]


class V2State:
    def __init__(self, tmp_dir: Path) -> None:
        self.tmp_dir = tmp_dir
        self.lock = threading.Lock()
        self.entries: list[dict[str, Any]] = []
        self.seen_ids: set[str] = set()
        self.seen_sha: set[str] = set()
        self.seen_master_urls: set[str] = set()
        self.dhash_buckets: list[dict[int, list[tuple[int, str]]]] = [{}, {}, {}, {}]
        self.rejected: dict[str, int] = {}
        self.dup_dhash = 0
        self.dup_sha = 0

    def reject(self, reason: str) -> None:
        with self.lock:
            self.rejected[reason] = self.rejected.get(reason, 0) + 1

    def dhash_duplicate(self, dh: int) -> str | None:
        for k in range(4):
            cv = (dh >> (16 * k)) & 0xFFFF
            bucket = self.dhash_buckets[k]
            for v in (cv, *(cv ^ (1 << b) for b in range(16))):
                lst = bucket.get(v)
                if not lst:
                    continue
                for other, oid in lst:
                    if v2_hamming(other, dh) <= V2_DEDUP_MAX_HAMMING:
                        return oid
        return None

    def unique_id(self, hint: str, prefix: str) -> str:
        base = f"{prefix}-{slugify(hint, 48)}"
        base = re.sub(r"-{2,}", "-", base).strip("-")[:72].rstrip("-")
        if not base or base == prefix:
            base = f"{prefix}-item"
        cid = base
        suffix = 2
        while cid in self.seen_ids:
            cid = f"{base[:66]}-{suffix}"
            suffix += 1
        return cid

    def try_commit(
        self,
        cand: dict[str, Any],
        metrics: dict[str, Any],
        master_sha: str,
        width: int,
        height: int,
        aspect_code: int,
    ) -> bool:
        with self.lock:
            if master_sha in self.seen_sha:
                self.dup_sha += 1
                return False
            dup = self.dhash_duplicate(int(metrics["dhash64"]))
            if dup is not None:
                self.dup_dhash += 1
                return False
            if cand["master_url"] in self.seen_master_urls:
                self.dup_dhash += 1
                return False
            cid = self.unique_id(cand["id_hint"], cand["prefix"])
            fx = V2_FX_CYCLE[len(self.entries) % len(V2_FX_CYCLE)]
            entry = {
                "id": cid,
                "title": v2_clean(cand["title"], 190) or cid,
                "source": cand["source"],
                "width": int(width),
                "height": int(height),
                "luma": float(f"{metrics['luma']:.4f}"),
                "color": [int(c) for c in metrics["color"]],
                "aspect": int(aspect_code),
                "tags": list(cand["tags"])[:V2_MAX_TAGS_PER_ENTRY],
                "license": cand["license"],
                "details": {
                    "master_url": cand["master_url"],
                    "thumb_url": cand["thumb_url"],
                    "attribution": v2_clean(cand["attribution"], 480) or v2_clean(cand["source"], 80),
                    "license_url": V2_LICENSE_URLS[cand["license"]],
                    "sha256": master_sha,
                    "dhash64": int(metrics["dhash64"]),
                    "default_fx": fx,
                },
            }
            self.entries.append(entry)
            self.seen_ids.add(cid)
            self.seen_sha.add(master_sha)
            self.seen_master_urls.add(cand["master_url"])
            dh = int(metrics["dhash64"])
            for k in range(4):
                cv = (dh >> (16 * k)) & 0xFFFF
                self.dhash_buckets[k].setdefault(cv, []).append((dh, cid))
            return True


def v2_process_candidate(state: V2State, cand: dict[str, Any]) -> bool:
    headers = cand.get("headers") or HTTP_HEADERS
    for field in (cand.get("title", ""), cand.get("attribution", ""), cand.get("master_url", ""), cand.get("thumb_url", ""), cand.get("id_hint", "")):
        if contains_forbidden(str(field)):
            state.reject("forbidden")
            return False
    metrics: dict[str, Any] | None = None
    if not cand.get("analyze_master"):
        try:
            thumb_bytes = v2_http_get_bytes(cand["thumb_url"], max_bytes=V2_THUMB_MAX_BYTES, headers=headers, timeout=25)
            with Image.open(io.BytesIO(thumb_bytes)) as timg:
                timg.load()
                metrics = v2_analyze_thumb(timg)
        except Exception:
            state.reject("thumb_error")
            return False
        ok, why = v2_thumb_passes(metrics)
        if not ok:
            state.reject(f"filter_{why}")
            return False
        with state.lock:
            if state.dhash_duplicate(int(metrics["dhash64"])) is not None:
                state.dup_dhash += 1
                return False
    tmp = state.tmp_dir / f"master-{threading.get_ident()}.bin"
    try:
        sha, _size = v2_download_master(cand["master_url"], tmp, V2_MASTER_MAX_BYTES, headers=headers, timeout=45)
        with Image.open(tmp) as mimg:
            width, height = mimg.size
            fmt = (mimg.format or "").upper()
        if fmt not in ("JPEG", "PNG"):
            state.reject("master_format")
            return False
        if width < V2_MIN_WIDTH or height < V2_MIN_HEIGHT or width > V2_MAX_DIM or height > V2_MAX_DIM:
            state.reject("dims")
            return False
        aspect_code = v2_aspect_code(width, height)
        if aspect_code is None:
            state.reject("aspect")
            return False
        if cand.get("expected_aspect") is not None and aspect_code != cand["expected_aspect"]:
            state.reject("aspect_mismatch")
            return False
        if metrics is None:
            # Single-request sources (Wikimedia): analyze the verified master at reduced scale.
            if width * height > 60_000_000:
                state.reject("huge_master")
                return False
            try:
                with Image.open(tmp) as mimg2:
                    mimg2.draft("RGB", (960, 960))
                    rgb = mimg2.convert("RGB")
                    if rgb.width > 480:
                        rgb = rgb.resize((480, max(1, round(480 * rgb.height / rgb.width))), Image.Resampling.LANCZOS)
                    metrics = v2_analyze_thumb(rgb)
            except Exception:
                state.reject("master_decode")
                return False
            ok, why = v2_thumb_passes(metrics)
            if not ok:
                state.reject(f"filter_{why}")
                return False
            with state.lock:
                if state.dhash_duplicate(int(metrics["dhash64"])) is not None:
                    state.dup_dhash += 1
                    return False
    except Exception:
        state.reject("master_error")
        return False
    finally:
        if tmp.exists():
            tmp.unlink()
    return state.try_commit(cand, metrics, sha, width, height, aspect_code)


def v2_run_candidates(state: V2State, candidates: list[dict[str, Any]], workers: int = 12, label: str = "") -> None:
    if not candidates:
        return
    print(f"  [v2] {label}: processing {len(candidates)} candidates with {workers} workers", flush=True)
    t0 = time.time()
    done = 0
    with cf.ThreadPoolExecutor(workers) as ex:
        futs = [ex.submit(v2_process_candidate, state, c) for c in candidates]
        for fut in cf.as_completed(futs):
            done += 1
            step = 25 if label.startswith("wikimedia") else 100
            if done % step == 0 or done == len(candidates):
                print(f"  [v2] {label}: {done}/{len(candidates)} done, accepted={len(state.entries)}, rejected={state.rejected}, dup_dhash={state.dup_dhash}, t={time.time()-t0:.0f}s", flush=True)

# ---- Candidate collectors (metadata scan only; downloads happen in the shared worker pool) ----

def v2_range_dims(url: str, headers: dict[str, str] | None = None) -> tuple[int, int, int] | None:
    """Read JPEG/PNG dimensions from the first 128 KiB via HTTP Range; returns (w, h, total_bytes)."""
    try:
        req = urllib.request.Request(url, headers={**(headers or HTTP_HEADERS), "Range": "bytes=0-131071"})
        with urllib.request.urlopen(req, timeout=15) as resp:
            b = resp.read(131072)
            cr = resp.headers.get("Content-Range") or ""
            cl = resp.headers.get("Content-Length") or ""
        total = int(cr.split("/")[-1]) if "/" in cr and cr.split("/")[-1].isdigit() else (int(cl) if cl.isdigit() else 0)
        if b[:2] == b"\xff\xd8":
            i = 2
            while i < len(b) - 9:
                if b[i] != 0xFF:
                    i += 1
                    continue
                m = b[i + 1]
                if m in (0xC0, 0xC1, 0xC2, 0xC3, 0xC5, 0xC6, 0xC7, 0xC9, 0xCA, 0xCB, 0xCD, 0xCE, 0xCF):
                    hh, ww = struct.unpack(">HH", b[i + 5 : i + 9])
                    return ww, hh, total
                if m in (0xD8, 0xD9) or 0xD0 <= m <= 0xD7:
                    i += 2
                    continue
                ln = struct.unpack(">H", b[i + 2 : i + 4])[0]
                i += 2 + ln
        elif b[:8] == b"\x89PNG\r\n\x1a\n":
            w, h = struct.unpack(">II", b[16:24])
            return w, h, total
    except Exception:
        return None
    return None


def v2_collect_wikimedia(supplement: bool = False) -> list[dict[str, Any]]:
    if supplement:
        print("\n[v2] Wikimedia Commons CC0 widescreen supplement scan...", flush=True)
    else:
        print("\n[v2] Wikimedia Commons Featured/Quality/Valued scan...", flush=True)
    t0 = time.time()
    width_buckets = (
        "filew:>1919 filew:<2400",
        "filew:>2399 filew:<2800",
        "filew:>2799 filew:<3200",
        "filew:>3199 filew:<3600",
        "filew:>3599 filew:<4200",
        "filew:>4199 filew:<5000",
        "filew:>4999 filew:<6000",
        "filew:>5999",
    )
    queries: list[str] = []
    if supplement:
        for b in width_buckets:
            queries.append(f'incategory:"CC-Zero" filetype:bitmap filemime:image/jpeg fileh:>1079 {b}')
    else:
        for base in (
            'incategory:"Quality images" insource:"CC BY 4.0" filemime:image/jpeg fileh:>1079',
            'incategory:"Quality images" haslicense:unrestricted filemime:image/jpeg fileh:>1079',
        ):
            for b in width_buckets:
                queries.append(f"{base} {b}")
        queries += [
            'incategory:"Quality images" insource:"CC BY 4.0" filemime:image/png fileh:>1079',
            'incategory:"Quality images" haslicense:unrestricted filemime:image/png fileh:>1079',
            'incategory:"Featured pictures on Wikimedia Commons" haslicense:unrestricted fileh:>1079',
            'incategory:"Featured pictures on Wikimedia Commons" insource:"CC BY 4.0" fileh:>1079',
            'incategory:"Featured pictures on Wikimedia Commons" haslicense:attribution fileh:>1079',
            'incategory:"Valued images" haslicense:unrestricted fileh:>1079',
        ]

    def search_meta(q: str) -> int:
        try:
            v2_pace("https://commons.wikimedia.org/w/api.php")
            d = http_get_json(
                "https://commons.wikimedia.org/w/api.php?"
                + urllib.parse.urlencode({"action": "query", "format": "json", "list": "search", "srsearch": q, "srnamespace": "6", "srlimit": "1"}),
                timeout=20,
            )
            return int(d.get("query", {}).get("searchinfo", {}).get("totalhits") or 0)
        except Exception:
            return 0

    def fetch_page(args: tuple[str, int]) -> list[dict[str, Any]]:
        q, offset = args
        params = {
            "action": "query",
            "format": "json",
            "generator": "search",
            "gsrsearch": q,
            "gsroffset": str(offset),
            "gsrnamespace": "6",
            "gsrlimit": "50",
            "prop": "imageinfo",
            "iiprop": "url|size|mime|extmetadata",
            "iiurlwidth": "1920",
        }
        d = None
        for attempt in range(5):
            try:
                v2_pace("https://commons.wikimedia.org/w/api.php")
                req = urllib.request.Request("https://commons.wikimedia.org/w/api.php?" + urllib.parse.urlencode(params), headers=WM_HEADERS)
                with urllib.request.urlopen(req, timeout=25) as resp:
                    d = json.loads(resp.read().decode("utf-8"))
                break
            except urllib.error.HTTPError as exc:
                if exc.code == 429:
                    time.sleep(0.7 * (attempt + 1))
                    continue
                return []
            except Exception:
                time.sleep(0.5 * (attempt + 1))
        if d is None:
            return []
        out: list[dict[str, Any]] = []
        for p in (d.get("query") or {}).get("pages", {}).values():
            ii = (p.get("imageinfo") or [{}])[0]
            if ii.get("mime") not in ("image/jpeg", "image/png"):
                continue
            w = int(ii.get("width") or 0)
            h = int(ii.get("height") or 0)
            if w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT:
                continue
            code = v2_aspect_code(w, h)
            if code is None:
                continue
            ext = ii.get("extmetadata") or {}
            sn = clean_text((ext.get("LicenseShortName") or {}).get("value", ""), 80)
            lc = clean_text((ext.get("License") or {}).get("value", ""), 80)
            lic = normalize_wikimedia_license(sn, lc)
            if not lic:
                continue
            orig = str(ii.get("url") or "").split("?")[0].strip()
            thumb1920 = str(ii.get("thumburl") or "").split("?")[0].strip()
            if not orig.startswith("https://upload.wikimedia.org/") or not thumb1920.startswith("https://"):
                continue
            if w == V2_MIN_WIDTH:
                master = orig
            elif thumb1920.startswith("https://thumb.wikimedia.org/") or thumb1920.startswith("https://upload.wikimedia.org/"):
                master = thumb1920
            else:
                rest = orig[len("https://upload.wikimedia.org/wikipedia/") :]
                parts = rest.split("/", 3)
                if len(parts) != 4:
                    continue
                repo, d1, d2, fname = parts
                master = f"https://thumb.wikimedia.org/wikipedia/{repo}/thumb/{d1}/{d2}/{fname}/1920px-{fname}"
            if "/1920px-" in thumb1920:
                thumb = thumb1920.replace("/1920px-", "/500px-")
            else:
                thumb = thumb1920
            if not v2_url_host_ok(master) or not v2_url_host_ok(thumb):
                continue
            ptitle = str(p.get("title") or "")
            title = clean_text(re.sub(r"^File:", "", re.sub(r"\.[^.]+$", "", ptitle)).replace("_", " "), 120)
            artist = clean_text((ext.get("Artist") or {}).get("value", ""), 90)
            attribution = f"{artist}, Wikimedia Commons ({lic})" if artist else f"Wikimedia Commons ({lic})"
            out.append(
                {
                    "prefix": "wm",
                    "source": "Wikimedia Commons",
                    "id_hint": re.sub(r"^File:", "", ptitle),
                    "title": title,
                    "attribution": attribution,
                    "license": lic,
                    "master_url": master,
                    "thumb_url": thumb,
                    "expected_aspect": code,
                    "tags": v2_tags_for("wikimedia", title),
                    "headers": WM_HEADERS,
                    "analyze_master": True,
                }
            )
        return out

    with cf.ThreadPoolExecutor(4) as ex:
        hit_counts = list(ex.map(search_meta, queries))
    per_query_cap = 6000 if supplement else 10_000
    jobs: list[tuple[str, int]] = []
    for q, hits in zip(queries, hit_counts):
        for off in range(0, min(hits, per_query_cap), 50):
            jobs.append((q, off))
    print(f"  [v2] Wikimedia: {len(queries)} queries, {len(jobs)} page requests, hits={sum(min(h, 10000) for h in hit_counts)}", flush=True)
    seen: set[str] = set()
    cands: list[dict[str, Any]] = []
    with cf.ThreadPoolExecutor(4) as ex:
        for i, res in enumerate(ex.map(fetch_page, jobs)):
            for c in res:
                if c["master_url"] in seen:
                    continue
                seen.add(c["master_url"])
                cands.append(c)
            if i % 100 == 0:
                print(f"  [v2] Wikimedia pages {i}/{len(jobs)} candidates={len(cands)} t={time.time()-t0:.0f}s", flush=True)
    cands.sort(key=lambda c: c["master_url"])
    if not supplement and len(cands) > 2450:
        cands = cands[:2450]
    if supplement and len(cands) > 1300:
        cands = cands[:1300]
    print(f"  [v2] Wikimedia: {len(cands)} candidates in {time.time()-t0:.0f}s", flush=True)
    return cands


def v2_collect_cleveland() -> list[dict[str, Any]]:
    print("\n[v2] Cleveland Museum of Art CC0 scan...", flush=True)
    t0 = time.time()

    def page(skip: int) -> list[dict[str, Any]]:
        try:
            d = http_get_json(f"https://openaccess-api.clevelandart.org/api/artworks/?cc0=1&has_image=1&limit=100&skip={skip}", timeout=20)
        except Exception:
            return []
        out: list[dict[str, Any]] = []
        for a in d.get("data", []):
            if str(a.get("share_license_status") or "").upper() != "CC0":
                continue
            im = (a.get("images") or {}).get("print") or {}
            web = ((a.get("images") or {}).get("web") or {}).get("url") or ""
            w = int(im.get("width") or 0)
            h = int(im.get("height") or 0)
            if w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT:
                continue
            code = v2_aspect_code(w, h)
            if code is None:
                continue
            master = str(im.get("url") or "").strip()
            if not v2_url_host_ok(master) or not v2_url_host_ok(web):
                continue
            title = clean_text(a.get("title") or f"Artwork {a.get('id')}", 120)
            creators = a.get("creators") or []
            creator = clean_text((creators[0] or {}).get("description", "") if creators else "", 90)
            date = clean_text(a.get("creation_date") or "", 40)
            attribution = ", ".join(p for p in (creator, date, "Cleveland Museum of Art (CC0)") if p)
            out.append(
                {
                    "prefix": "cle",
                    "source": "Cleveland Museum of Art",
                    "id_hint": f"{a.get('accession_number') or a.get('id')}-{title}",
                    "title": title,
                    "attribution": attribution,
                    "license": "CC0-1.0",
                    "master_url": master,
                    "thumb_url": web,
                    "expected_aspect": code,
                    "tags": v2_tags_for("cleveland", title, [str(a.get("type") or "")]),
                    "headers": HTTP_HEADERS,
                }
            )
        return out

    cands: list[dict[str, Any]] = []
    with cf.ThreadPoolExecutor(8) as ex:
        for res in ex.map(page, range(0, 41_906, 100)):
            cands.extend(res)
    print(f"  [v2] Cleveland: {len(cands)} candidates in {time.time()-t0:.0f}s", flush=True)
    return cands


def v2_download_file(url: str, dest: Path, max_bytes: int) -> None:
    if dest.is_file() and 0 < dest.stat().st_size <= max_bytes:
        return
    tmp = dest.with_suffix(dest.suffix + ".part")
    hasher = hashlib.sha256()
    total = 0
    req = urllib.request.Request(url, headers=HTTP_HEADERS)
    with urllib.request.urlopen(req, timeout=120) as resp:
        if resp.status != 200:
            raise RuntimeError(f"HTTP {resp.status} for {url}")
        with tmp.open("wb") as fh:
            while True:
                chunk = resp.read(1 << 20)
                if not chunk:
                    break
                total += len(chunk)
                if total > max_bytes:
                    raise RuntimeError(f"{url} exceeds {max_bytes} bytes")
                hasher.update(chunk)
                fh.write(chunk)
    tmp.rename(dest)


def v2_collect_nga(tmp_dir: Path) -> list[dict[str, Any]]:
    print("\n[v2] National Gallery of Art open data scan...", flush=True)
    t0 = time.time()
    base = "https://raw.githubusercontent.com/NationalGalleryOfArt/opendata/main/data/"
    images_csv = tmp_dir / "nga_published_images.csv"
    objects_csv = tmp_dir / "nga_objects.csv"
    try:
        v2_download_file(base + "published_images.csv", images_csv, 200 * 1024 * 1024)
        v2_download_file(base + "objects.csv", objects_csv, 200 * 1024 * 1024)
    except Exception as exc:
        print(f"  [warn] NGA open data unavailable: {exc}", flush=True)
        return []
    meta: dict[str, tuple[str, str]] = {}
    csv.field_size_limit(10**8)
    with objects_csv.open(newline="", encoding="utf-8-sig") as fh:
        for row in csv.DictReader(fh):
            meta[str(row.get("objectid") or "")] = (
                clean_text(row.get("title") or "", 120),
                clean_text(row.get("attribution") or row.get("attributioninverted") or "", 120),
            )
    cands: list[dict[str, Any]] = []
    seen: set[str] = set()
    with images_csv.open(newline="", encoding="utf-8-sig") as fh:
        for row in csv.DictReader(fh):
            if str(row.get("openaccess") or "").strip().lower() not in ("1", "true", "yes"):
                continue
            w = int(row.get("width") or 0)
            h = int(row.get("height") or 0)
            if w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT:
                continue
            code = v2_aspect_code(w, h)
            if code is None:
                continue
            iiif = str(row.get("iiifurl") or "").strip().rstrip("/")
            if not iiif.startswith("https://api.nga.gov/iiif/"):
                continue
            uuid = str(row.get("uuid") or "")
            if uuid in seen:
                continue
            seen.add(uuid)
            if w >= 3840 and h >= 2160:
                mw = 3840
            elif w >= 2560 and h >= 1440:
                mw = 2560
            else:
                mw = 1920
            master = f"{iiif}/full/{mw},/0/default.jpg"
            thumb = f"{iiif}/full/480,/0/default.jpg"
            if not v2_url_host_ok(master) or not v2_url_host_ok(thumb):
                continue
            oid = str(row.get("depictstmsobjectid") or "").strip()
            title, attrib = meta.get(oid, ("", ""))
            title = title or f"NGA Artwork {oid or uuid[:8]}"
            attribution = ", ".join(p for p in (attrib, "National Gallery of Art (CC0)") if p)
            cands.append(
                {
                    "prefix": "nga",
                    "source": "National Gallery of Art",
                    "id_hint": f"{oid}-{title}" if oid else f"{uuid[:8]}-{title}",
                    "title": title,
                    "attribution": attribution,
                    "license": "CC0-1.0",
                    "master_url": master,
                    "thumb_url": thumb,
                    "expected_aspect": code,
                    "tags": v2_tags_for("nga", title),
                    "headers": HTTP_HEADERS,
                }
            )
    print(f"  [v2] NGA: {len(cands)} candidates in {time.time()-t0:.0f}s", flush=True)
    return cands


def v2_collect_smk() -> list[dict[str, Any]]:
    print("\n[v2] SMK (Denmark) public-domain scan...", flush=True)
    t0 = time.time()

    def page(off: int) -> list[dict[str, Any]]:
        try:
            d = http_get_json(
                f"https://api.smk.dk/api/v1/art/search/?keys=*&filters=%5Bpublic_domain:true%5D,%5Bhas_image:true%5D&offset={off}&rows=100",
                timeout=20,
            )
        except Exception:
            return []
        out: list[dict[str, Any]] = []
        for it in d.get("items", []):
            if not it.get("public_domain"):
                continue
            w = int(it.get("image_width") or 0)
            h = int(it.get("image_height") or 0)
            if w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT:
                continue
            code = v2_aspect_code(w, h)
            if code is None:
                continue
            iiif = str(it.get("image_iiif_id") or "").strip().rstrip("/")
            if not iiif.startswith("https://iip.smk.dk/iiif/"):
                continue
            mw = 2560 if (w >= 2560 and h >= 1440) else 1920
            master = f"{iiif}/full/{mw},/0/default.jpg"
            thumb = f"{iiif}/full/480,/0/default.jpg"
            if not v2_url_host_ok(master) or not v2_url_host_ok(thumb):
                continue
            titles = it.get("titles") or []
            title = clean_text((titles[0] or {}).get("title", "") if titles else "", 120) or f"SMK {it.get('object_number')}"
            creators = it.get("production") or []
            creator = ""
            if creators:
                creator = clean_text((creators[0] or {}).get("creator") or "", 90)
            attribution = ", ".join(p for p in (creator, "Statens Museum for Kunst (SMK), Public Domain") if p)
            out.append(
                {
                    "prefix": "smk",
                    "source": "Statens Museum for Kunst (SMK)",
                    "id_hint": f"{it.get('object_number') or ''}-{title}",
                    "title": title,
                    "attribution": attribution,
                    "license": "Public Domain",
                    "master_url": master,
                    "thumb_url": thumb,
                    "expected_aspect": code,
                    "tags": v2_tags_for("smk", title),
                    "headers": HTTP_HEADERS,
                }
            )
        return out

    cands: list[dict[str, Any]] = []
    with cf.ThreadPoolExecutor(8) as ex:
        for res in ex.map(page, range(0, 39_566, 100)):
            cands.extend(res)
    print(f"  [v2] SMK: {len(cands)} candidates in {time.time()-t0:.0f}s", flush=True)
    return cands


def v2_collect_wellcome() -> list[dict[str, Any]]:
    print("\n[v2] Wellcome Collection image scan (multi-query, API page cap 100)...", flush=True)
    t0 = time.time()
    terms = (
        "", "portrait", "photograph", "painting", "illustration", "drawing", "art", "medicine",
        "landscape", "poster", "map", "manuscript", "architecture", "science", "nature", "bird",
        "flower", "ship",
    )

    def fetch_job(job: tuple[str, int]) -> tuple[str, list[dict[str, Any]]]:
        term, page = job
        url = f"https://api.wellcomecollection.org/catalogue/v2/images?pageSize=100&page={page}"
        if term:
            url += "&query=" + urllib.parse.quote(term)
        try:
            d = http_get_json(url, timeout=20)
        except Exception:
            return term, []
        out: list[dict[str, Any]] = []
        for r in d.get("results", []):
            code = v2_aspect_code_float(r.get("aspectRatio"))
            if code is None:
                continue
            th = r.get("thumbnail") or {}
            lic = th.get("license") or {}
            lid = str(lic.get("id") or "").lower()
            lurl = str(lic.get("url") or "").lower()
            if lid == "pdm":
                lic_tag = "Public Domain"
            elif lid in ("cc-0", "cc0"):
                lic_tag = "CC0-1.0"
            elif lid == "cc-by" and "by/4.0" in lurl:
                lic_tag = "CC-BY-4.0"
            else:
                continue
            info_url = str(th.get("url") or "")
            if "/image/" not in info_url or not info_url.endswith("/info.json"):
                continue
            image_id = info_url.split("/image/", 1)[1].rsplit("/info.json", 1)[0]
            if not image_id or "/" in image_id:
                continue
            out.append(
                {
                    "image_id": image_id,
                    "code": code,
                    "lic_tag": lic_tag,
                    "info_url": info_url,
                    "title": clean_text((r.get("source") or {}).get("title") or f"Wellcome {image_id}", 120),
                    "credit": clean_text(th.get("credit") or "Wellcome Collection", 90),
                }
            )
        return term, out

    try:
        first = http_get_json("https://api.wellcomecollection.org/catalogue/v2/images?pageSize=100&page=1", timeout=20)
        total = int(first.get("totalResults") or 0)
    except Exception as exc:
        print(f"  [warn] Wellcome API unavailable: {exc}", flush=True)
        return []
    jobs: list[tuple[str, int]] = []
    for term in terms:
        try:
            d0 = first if not term else http_get_json(
                "https://api.wellcomecollection.org/catalogue/v2/images?pageSize=100&page=1&query=" + urllib.parse.quote(term),
                timeout=20,
            )
            pages = min(int(d0.get("totalPages") or 0), 100)
        except Exception:
            pages = 0
        for page in range(1, pages + 1):
            jobs.append((term, page))
    print(f"  [v2] Wellcome: {len(terms)} queries, {len(jobs)} page requests (total {total} images)", flush=True)
    seen_ids: set[str] = set()
    cands: list[dict[str, Any]] = []
    pending: list[dict[str, Any]] = []
    with cf.ThreadPoolExecutor(8) as ex:
        for _term, res in ex.map(fetch_job, jobs):
            for r in res:
                if r["image_id"] in seen_ids:
                    continue
                seen_ids.add(r["image_id"])
                pending.append(r)

    def enrich(r: dict[str, Any]) -> dict[str, Any] | None:
        try:
            info = http_get_json(r["info_url"], timeout=15)
            w = int(info.get("width") or 0)
            h = int(info.get("height") or 0)
        except Exception:
            return None
        if w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT or v2_aspect_code(w, h) != r["code"]:
            return None
        base = f"https://iiif.wellcomecollection.org/image/{r['image_id']}"
        if w >= 3840 and h >= 2160:
            mw = 3840
        elif w >= 2560 and h >= 1440:
            mw = 2560
        else:
            mw = 1920
        master = f"{base}/full/{mw},/0/default.jpg"
        thumb = f"{base}/full/480,/0/default.jpg"
        if not v2_url_host_ok(master) or not v2_url_host_ok(thumb):
            return None
        return {
            "prefix": "wc",
            "source": "Wellcome Collection",
            "id_hint": f"{r['image_id']}-{r['title']}",
            "title": r["title"],
            "attribution": f"{r['credit']}, Wellcome Collection ({r['lic_tag']})",
            "license": r["lic_tag"],
            "master_url": master,
            "thumb_url": thumb,
            "expected_aspect": r["code"],
            "tags": v2_tags_for("wellcome", r["title"]),
            "headers": HTTP_HEADERS,
        }

    with cf.ThreadPoolExecutor(8) as ex:
        for res in ex.map(enrich, pending):
            if res is not None:
                cands.append(res)
    print(f"  [v2] Wellcome: {len(cands)} candidates from {len(seen_ids)} unique images in {time.time()-t0:.0f}s", flush=True)
    return cands


def v2_collect_aic() -> list[dict[str, Any]]:
    print("\n[v2] Art Institute of Chicago CC0 scan...", flush=True)
    t0 = time.time()

    def page(n: int) -> list[dict[str, Any]]:
        try:
            d = http_get_json(
                f"https://api.artic.edu/api/v1/artworks/search?limit=100&page={n}&fields=id,title,image_id,is_public_domain,thumbnail,artist_title,date_display&query[term][is_public_domain]=true",
                headers=AIC_HEADERS,
                timeout=20,
            )
        except Exception:
            return []
        out: list[dict[str, Any]] = []
        for a in d.get("data", []):
            th = a.get("thumbnail") or {}
            w = int(th.get("width") or 0)
            h = int(th.get("height") or 0)
            if not a.get("image_id") or w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT:
                continue
            code = v2_aspect_code(w, h)
            if code is None:
                continue
            image_id = a["image_id"]
            try:
                info = http_get_json(f"https://www.artic.edu/iiif/2/{image_id}/info.json", headers=AIC_HEADERS, timeout=15)
            except Exception:
                continue
            sizes = [s for s in (info.get("sizes") or []) if int(s.get("width", 0)) >= V2_MIN_WIDTH and int(s.get("height", 0)) >= V2_MIN_HEIGHT]
            if not sizes:
                continue
            pick = min(sizes, key=lambda s: int(s["width"]) * int(s["height"]))
            mw, mh = int(pick["width"]), int(pick["height"])
            if v2_aspect_code(mw, mh) != code:
                continue
            thumb_candidates = [s for s in (info.get("sizes") or []) if int(s.get("width", 0)) >= 480]
            if not thumb_candidates:
                continue
            tw = min(thumb_candidates, key=lambda s: int(s["width"]))["width"]
            master = f"https://www.artic.edu/iiif/2/{image_id}/full/{mw},/0/default.jpg"
            thumb = f"https://www.artic.edu/iiif/2/{image_id}/full/{tw},/0/default.jpg"
            if not v2_url_host_ok(master) or not v2_url_host_ok(thumb):
                continue
            title = clean_text(a.get("title") or f"Artwork {a.get('id')}", 120)
            artist = clean_text(a.get("artist_title") or "Unknown Artist", 90)
            date = clean_text(a.get("date_display") or "", 40)
            attribution = ", ".join(p for p in (artist, date, "Art Institute of Chicago (CC0)") if p)
            out.append(
                {
                    "prefix": "aic",
                    "source": "Art Institute of Chicago IIIF",
                    "id_hint": f"{a.get('id')}-{title}",
                    "title": title,
                    "attribution": attribution,
                    "license": "CC0-1.0",
                    "master_url": master,
                    "thumb_url": thumb,
                    "expected_aspect": code,
                    "tags": v2_tags_for("artic", title),
                    "headers": AIC_HEADERS,
                }
            )
        return out

    cands: list[dict[str, Any]] = []
    with cf.ThreadPoolExecutor(8) as ex:
        for res in ex.map(page, range(1, 625)):
            cands.extend(res)
    print(f"  [v2] AIC: {len(cands)} candidates in {time.time()-t0:.0f}s", flush=True)
    return cands


def v2_collect_esa() -> list[dict[str, Any]]:
    print("\n[v2] ESA/Hubble image listing scan...", flush=True)
    try:
        raw = v2_http_get_bytes("https://esahubble.org/images/viewall/", max_bytes=4 * 1024 * 1024, timeout=25).decode("utf-8", "ignore")
    except Exception as exc:
        print(f"  [warn] ESA/Hubble listing unavailable: {exc}", flush=True)
        return []
    items = re.findall(r"\{\s*id:\s*'([^']+)',\s*title:\s*'([^']*)',\s*width:\s*(\d+),\s*height:\s*(\d+),", raw)
    cands: list[dict[str, Any]] = []
    seen: set[str] = set()
    for iid, title, w_s, h_s in items:
        if iid in seen:
            continue
        seen.add(iid)
        w, h = int(w_s), int(h_s)
        code = v2_aspect_code(w, h)
        if code is None or w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT:
            continue
        master = f"https://cdn.esahubble.org/archives/images/large/{iid}.jpg"
        thumb = f"https://cdn.esahubble.org/archives/images/thumb300y/{iid}.jpg"
        if not v2_url_host_ok(master) or not v2_url_host_ok(thumb):
            continue
        clean_title = clean_text(html.unescape(title), 120) or iid
        cands.append(
            {
                "prefix": "esa",
                "source": "ESA/Hubble",
                "id_hint": f"{iid}-{clean_title}",
                "title": clean_title,
                "attribution": f"ESA/Hubble, {clean_title} (CC BY 4.0)",
                "license": "CC-BY-4.0",
                "master_url": master,
                "thumb_url": thumb,
                "expected_aspect": code,
                "tags": v2_tags_for("esa", clean_title, ["space", "hubble"]),
                "headers": HTTP_HEADERS,
            }
        )
    print(f"  [v2] ESA/Hubble: {len(cands)} candidates", flush=True)
    return cands


def v2_collect_nasa() -> list[dict[str, Any]]:
    """NASA Image Library with per-work license checks (never blindly US-PD for ESA/STScI credits)."""
    print("\n[v2] NASA Image and Video Library scan (per-work license checks)...", flush=True)
    t0 = time.time()
    queries = ("artemis", "earth from space", "nebula", "aurora", "hubble", "webb", "galaxy", "saturn", "milky way", "mars", "jupiter", "space station")
    items: list[tuple[dict[str, Any], str]] = []
    seen: set[str] = set()
    for q in queries:
        try:
            d = http_get_json(
                "https://images-api.nasa.gov/search?" + urllib.parse.urlencode({"q": q, "media_type": "image", "page_size": "100"}),
                timeout=20,
            )
        except Exception:
            continue
        for it in d.get("collection", {}).get("items", []):
            meta = (it.get("data") or [{}])[0]
            nid = str(meta.get("nasa_id") or "").strip()
            if not nid or nid in seen:
                continue
            seen.add(nid)
            items.append((meta, nid))

    def resolve(args: tuple[dict[str, Any], str]) -> dict[str, Any] | None:
        meta, nid = args
        credit = " ".join(str(meta.get(k) or "") for k in ("center", "secondary_creator", "photographer", "title", "description"))[:4000]
        low = credit.lower()
        if any(x in low for x in ("copyright", "©", "all rights reserved", "getty", "alamy", "shutterstock")):
            return None
        third_party = any(x in low for x in ("esa", "european space agency", "stsci", "space telescope science institute", "canadian space agency"))
        lic = "CC-BY-4.0" if third_party else "US-PD"
        try:
            assets = http_get_json(
                f"https://images-assets.nasa.gov/image/{urllib.parse.quote(nid, safe='')}/collection.json",
                timeout=15,
            )
        except Exception:
            return None
        if not isinstance(assets, list):
            return None
        jpgs = [u for u in assets if isinstance(u, str) and u.lower().endswith((".jpg", ".jpeg"))]

        def to_https(u: str) -> str:
            return "https://" + u[len("http://") :] if u.startswith("http://") else u

        def safe_url(u: str) -> str:
            parsed = urllib.parse.urlparse(to_https(u))
            return urllib.parse.urlunparse(parsed._replace(path=urllib.parse.quote(urllib.parse.unquote(parsed.path), safe="/~.-_")))

        large = next((u for u in jpgs if "~large." in u.lower()), None)
        medium = next((u for u in jpgs if "~medium." in u.lower()), None)
        small = next((u for u in jpgs if "~small." in u.lower()), None)
        thumb = next((u for u in jpgs if "~thumb." in u.lower()), None)
        if not large:
            return None
        master = safe_url(large)
        thumb_url = safe_url(small or medium or thumb or large)
        if not v2_url_host_ok(master) or not v2_url_host_ok(thumb_url):
            return None
        title = clean_text(meta.get("title") or nid, 120)
        center = clean_text(meta.get("center") or "NASA", 60)
        if third_party:
            attribution = f"{center} / NASA / ESA credit: {title} (CC BY 4.0)"
        else:
            attribution = f"{center} / NASA (US Public Domain)"
        return {
            "prefix": "nasa",
            "source": "NASA Image and Video Library",
            "id_hint": nid,
            "title": title,
            "attribution": attribution,
            "license": lic,
            "master_url": master,
            "thumb_url": thumb_url,
            "expected_aspect": None,
            "tags": v2_tags_for("nasa", title, ["space"]),
            "headers": HTTP_HEADERS,
        }

    cands: list[dict[str, Any]] = []
    with cf.ThreadPoolExecutor(8) as ex:
        for res in ex.map(resolve, items):
            if res is not None:
                cands.append(res)
    print(f"  [v2] NASA: {len(cands)} candidates (checked {len(items)} items) in {time.time()-t0:.0f}s", flush=True)
    return cands


def v2_collect_met(max_objects: int = 2400) -> list[dict[str, Any]]:
    print("\n[v2] The Met Open Access scan (v1.1 search, gentle pacing)...", flush=True)
    t0 = time.time()
    queries = ("painting", "landscape", "photograph", "seascape", "cityscape", "garden", "architecture", "portrait")
    ids: list[int] = []
    seen: set[int] = set()
    for q in queries:
        for off in (0, 100, 200, 300):
            if len(ids) >= max_objects:
                break
            try:
                d = http_get_json(
                    f"https://collectionapi.metmuseum.org/public/collection/v1.1/search?hasImages=true&isPublicDomain=true&q={urllib.parse.quote(q)}&limit=100&offset={off}",
                    timeout=20,
                )
            except Exception:
                continue
            for oid in d.get("objectIDs") or []:
                if isinstance(oid, int) and oid not in seen:
                    seen.add(oid)
                    ids.append(oid)
    ids = ids[:max_objects]
    print(f"  [v2] Met: {len(ids)} candidate object ids", flush=True)
    blocked = {"count": 0}

    def probe(oid: int) -> dict[str, Any] | None:
        if blocked["count"] > 40:
            return None
        try:
            time.sleep(0.05)
            o = http_get_json(f"https://collectionapi.metmuseum.org/public/collection/v1/objects/{oid}", timeout=15, retries=1)
            if not o.get("isPublicDomain"):
                return None
            master = str(o.get("primaryImage") or "").strip()
            thumb = str(o.get("primaryImageSmall") or "").strip()
            if not master or not thumb or not v2_url_host_ok(master) or not v2_url_host_ok(thumb):
                return None
            dims = v2_range_dims(master)
            if not dims:
                return None
            w, h, total = dims
            if w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT or total > 24 * 1024 * 1024:
                return None
            code = v2_aspect_code(w, h)
            if code is None:
                return None
            title = clean_text(o.get("title") or f"Met Object {oid}", 120)
            artist = clean_text(o.get("artistDisplayName") or "Unknown Artist", 90)
            date = clean_text(o.get("objectDate") or "", 40)
            attribution = ", ".join(p for p in (artist, date, "The Metropolitan Museum of Art (CC0)") if p)
            return {
                "prefix": "met",
                "source": "The Met Open Access",
                "id_hint": f"{oid}-{title}",
                "title": title,
                "attribution": attribution,
                "license": "CC0-1.0",
                "master_url": master,
                "thumb_url": thumb,
                "expected_aspect": code,
                "tags": v2_tags_for("met", title, [str(o.get("classification") or "")]),
                "headers": HTTP_HEADERS,
            }
        except urllib.error.HTTPError as exc:
            if exc.code == 403:
                blocked["count"] += 1
            return None
        except Exception:
            return None

    cands: list[dict[str, Any]] = []
    with cf.ThreadPoolExecutor(6) as ex:
        for res in ex.map(probe, ids):
            if res is not None:
                cands.append(res)
    print(f"  [v2] Met: {len(cands)} candidates in {time.time()-t0:.0f}s (403s={blocked['count']})", flush=True)
    return cands


# ---- Catalog writer, report, and offline verifier ----

def v2_build_catalog(state: V2State, out_dir: Path, generated_at: str) -> dict[str, Any]:
    entries = sorted(state.entries, key=lambda e: e["id"])
    n = len(entries)
    if n == 0:
        raise RuntimeError("no v2 entries to write")
    if n > V2_MAX_ENTRIES:
        entries = entries[:V2_MAX_ENTRIES]
        n = len(entries)
    shard_count = min(V2_SHARD_COUNT, n)
    chunk = (n + shard_count - 1) // shard_count
    actual_shards = (n + chunk - 1) // chunk
    for i, e in enumerate(entries):
        e["shard_id"] = i // chunk
        e["detail_index"] = i % chunk
        if not e["tags"]:
            e["tags"] = [slugify(e["source"], 24)]
        e["tags"] = e["tags"][:V2_MAX_TAGS_PER_ENTRY]
    # Index
    index_raw = v2_encode_index_raw(entries, actual_shards)
    if len(index_raw) > V2_MAX_INDEX_RAW_BYTES:
        raise RuntimeError(f"index_raw {len(index_raw)} exceeds {V2_MAX_INDEX_RAW_BYTES}")
    index_lz4 = lz4_block_compress(index_raw)
    if len(index_lz4) > V2_MAX_INDEX_LZ4_BYTES:
        raise RuntimeError(f"index_lz4 {len(index_lz4)} exceeds {V2_MAX_INDEX_LZ4_BYTES}")
    # Details shards
    out_dir.mkdir(parents=True, exist_ok=True)
    for stale in out_dir.glob("details-*.lz4"):
        stale.unlink()
    shard_refs: list[dict[str, Any]] = []
    details_lz4_total = 0
    details_raw_total = 0
    for s in range(actual_shards):
        shard_entries = [e for e in entries if e["shard_id"] == s]
        details = [e["details"] for e in shard_entries]
        raw = v2_encode_details_raw(s, details)
        if len(raw) > V2_MAX_DETAILS_RAW_BYTES:
            raise RuntimeError(f"details shard {s} raw {len(raw)} exceeds cap")
        lz4 = lz4_block_compress(raw)
        if len(lz4) > V2_MAX_DETAILS_LZ4_BYTES:
            raise RuntimeError(f"details shard {s} lz4 {len(lz4)} exceeds cap")
        fname = f"details-{s:02d}.lz4"
        (out_dir / fname).write_bytes(lz4)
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
    (out_dir / "index.lz4").write_bytes(index_lz4)
    manifest = {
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
    manifest["signature"] = {"alg": "sha256-digest", "key_id": V2_SIGNATURE_KEY_ID, "value_hex": digest}
    manifest_bytes = (json.dumps(manifest, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    if len(manifest_bytes) > V2_MAX_MANIFEST_BYTES:
        raise RuntimeError("manifest exceeds 256 KiB cap")
    (out_dir / "manifest.json").write_bytes(manifest_bytes)
    # Report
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
        "generated_at": generated_at,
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
        "dedup": {
            "method": "4x16-bit chunk buckets + exact 64-bit Hamming verification (pigeonhole)",
            "max_hamming": V2_DEDUP_MAX_HAMMING,
            "duplicates_rejected": state.dup_dhash + state.dup_sha,
        },
        "rejected": dict(sorted(state.rejected.items())),
        "policy": {
            "license_whitelist": sorted(ALLOWED_LICENSES),
            "aspect_tolerances": {"16:9": "±1%", "16:10": "±1%", "21:9": "±3%"},
            "min_master": f"{V2_MIN_WIDTH}x{V2_MIN_HEIGHT}",
            "nasa_policy": "per-work license verification: third-party ESA/STScI/CSA credits preserved as CC-BY-4.0; copyright/getty/alamy/shutterstock credits rejected",
            "excluded": ["Pexels", "Unsplash", "Pixabay", "Wallhaven", "CC-BY-SA", "CC-BY-NC", "CC-BY-ND"],
        },
    }
    (out_dir / "curation-report.json").write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return {
        "entry_count": n,
        "index_lz4_bytes": len(index_lz4),
        "index_raw_bytes": len(index_raw),
        "details_lz4_bytes": details_lz4_total,
        "details_raw_bytes": details_raw_total,
        "digest": digest,
        "report": report,
    }


def v2_parse_index_raw(raw: bytes) -> tuple[list[dict[str, Any]], list[str], list[str], list[str], int]:
    if len(raw) < V2_INDEX_HEADER_SIZE or raw[:8] != V2_INDEX_MAGIC:
        raise ValueError("index magic mismatch")
    version, flags, entry_count, shard_count, tag_count, lic_count, src_count, blob_len = struct.unpack("<HHIHHHHI", raw[8:28])
    if version != 1 or flags != 0:
        raise ValueError("index version/flags invalid")
    if not (1 <= entry_count <= V2_MAX_ENTRIES) or not (1 <= shard_count <= 64):
        raise ValueError("index counts out of range")
    tables = (tag_count + lic_count + src_count) * 6
    blob_off = V2_INDEX_HEADER_SIZE + tables + entry_count * V2_INDEX_RECORD_SIZE
    if blob_off + blob_len != len(raw):
        raise ValueError("index layout length mismatch")
    blob = raw[blob_off:]

    def tstr(off: int, ln: int) -> str:
        if off + ln > len(blob):
            raise ValueError("string ref outside blob")
        try:
            s = blob[off : off + ln].decode("utf-8")
        except UnicodeDecodeError as exc:
            raise ValueError(f"string table utf-8 error: {exc}") from exc
        if not s or any(ord(c) < 0x20 or ord(c) == 0x7F for c in s):
            raise ValueError("empty/control string")
        return s

    cur = V2_INDEX_HEADER_SIZE
    tags, licenses, sources = [], [], []
    for arr, count, label in ((tags, tag_count, "tag"), (licenses, lic_count, "license"), (sources, src_count, "source")):
        for _ in range(count):
            off, ln = struct.unpack("<IH", raw[cur : cur + 6])
            cur += 6
            arr.append(tstr(off, ln))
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
        eid = tstr(id_off, id_len)
        title = tstr(title_off, title_len)
        if not ID_RE.match(eid) or eid <= prev_id:
            raise ValueError(f"entry id invalid/unsorted: {eid!r}")
        prev_id = eid
        if w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT or w > V2_MAX_DIM or h > V2_MAX_DIM:
            raise ValueError(f"{eid}: dims out of range {w}x{h}")
        if v2_aspect_code(w, h) != aspect_code:
            raise ValueError(f"{eid}: aspect mismatch")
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

    def tstr(off: int, ln: int) -> str:
        if off + ln > len(blob):
            raise ValueError("details string outside blob")
        try:
            s = blob[off : off + ln].decode("utf-8")
        except UnicodeDecodeError as exc:
            raise ValueError(f"details utf-8 error: {exc}") from exc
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
        master = tstr(m_off, m_len)
        thumb = tstr(t_off, t_len)
        attribution = tstr(a_off, a_len)
        lic_url = tstr(l_off, l_len)
        if not v2_url_host_ok(master):
            raise ValueError(f"master_url host rejected: {master}")
        if not v2_url_host_ok(thumb):
            raise ValueError(f"thumb_url host rejected: {thumb}")
        if not lic_url.startswith("https://"):
            raise ValueError("license_url must be https")
        if len(sha) != 64 or sha == "0" * 64:
            raise ValueError("invalid master sha256")
        if fx >= len(V2_FX_CYCLE):
            raise ValueError("fx code out of range")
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


def verify_v2(out_dir: Path) -> int:
    errors: list[str] = []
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
    if not isinstance(manifest.get("revision"), int) or manifest["revision"] < 1:
        errors.append("invalid revision")
    if not isinstance(manifest.get("entry_count"), int) or not (1 <= manifest["entry_count"] <= V2_MAX_ENTRIES):
        errors.append("invalid entry_count")
    if not HEX64_RE.match(str(manifest.get("index_lz4_sha256") or "")):
        errors.append("invalid index_lz4_sha256")
    if not (0 < int(manifest.get("index_lz4_bytes") or 0) <= V2_MAX_INDEX_LZ4_BYTES):
        errors.append("index_lz4_bytes out of range")
    if not (0 < int(manifest.get("index_raw_bytes") or 0) <= V2_MAX_INDEX_RAW_BYTES):
        errors.append("index_raw_bytes out of range")
    shards = manifest.get("details_shards") or []
    if not (1 <= len(shards) <= 64):
        errors.append("details_shards count out of range")
    for i, sh in enumerate(shards):
        if sh.get("shard") != i:
            errors.append(f"shard {i}: not positional")
        if not re.match(r"^details-[a-z0-9-]+\.lz4$", str(sh.get("file") or "")):
            errors.append(f"shard {i}: invalid file name")
        if not HEX64_RE.match(str(sh.get("sha256") or "")):
            errors.append(f"shard {i}: invalid sha256")
        if not (0 < int(sh.get("lz4_bytes") or 0) <= V2_MAX_DETAILS_LZ4_BYTES):
            errors.append(f"shard {i}: lz4_bytes out of range")
        if not (0 < int(sh.get("raw_bytes") or 0) <= V2_MAX_DETAILS_RAW_BYTES):
            errors.append(f"shard {i}: raw_bytes out of range")
    if sum(int(sh.get("entry_count") or 0) for sh in shards) != manifest.get("entry_count"):
        errors.append("shard entry_count sum != entry_count")
    sig = manifest.get("signature") or {}
    if sig.get("alg") != "sha256-digest" or sig.get("key_id") != V2_SIGNATURE_KEY_ID:
        errors.append("invalid signature block")
    payload = v2_manifest_payload(manifest)
    expected_digest = hashlib.sha256(payload.encode("utf-8")).hexdigest()
    if sig.get("value_hex") != expected_digest:
        errors.append(f"manifest digest mismatch: {sig.get('value_hex')!r} != {expected_digest!r}")

    entries: list[dict[str, Any]] = []
    index_lz4 = b""
    index_path = out_dir / "index.lz4"
    try:
        index_lz4 = index_path.read_bytes()
        if len(index_lz4) != manifest.get("index_lz4_bytes"):
            errors.append("index.lz4 size mismatch")
        if hashlib.sha256(index_lz4).hexdigest() != manifest.get("index_lz4_sha256"):
            errors.append("index.lz4 sha256 mismatch")
        raw = lz4_block_decompress(index_lz4, int(manifest["index_raw_bytes"]))
        entries, tags, licenses, sources, shard_count = v2_parse_index_raw(raw)
        if len(entries) != manifest.get("entry_count"):
            errors.append("index entry count != manifest entry_count")
        if shard_count != len(shards):
            errors.append("index shard_count != manifest shards")
    except Exception as exc:
        errors.append(f"index error: {exc}")

    all_details: list[tuple[str, dict[str, Any]]] = []
    details_lz4_total = 0
    for sh in shards:
        p = out_dir / str(sh.get("file"))
        try:
            comp = p.read_bytes()
            details_lz4_total += len(comp)
            if len(comp) != sh.get("lz4_bytes"):
                errors.append(f"{p.name}: size mismatch")
            if hashlib.sha256(comp).hexdigest() != sh.get("sha256"):
                errors.append(f"{p.name}: sha256 mismatch")
            raw = lz4_block_decompress(comp, int(sh["raw_bytes"]))
            dets = v2_parse_details_raw(raw, sh)
            for d in dets:
                all_details.append((str(sh["file"]), d))
        except Exception as exc:
            errors.append(f"{p.name}: {exc}")

    # Forbidden source policy (checked on decoded strings, never raw binary records).
    for e in entries:
        for text in [e["id"], e["title"], e["source"], e["license"], *e["tags"]]:
            if contains_forbidden(text):
                errors.append(f"{e['id']}: forbidden source substring in index string {text!r}")
    for _fname, d in all_details:
        for text in (d["master_url"], d["thumb_url"], d["attribution"]):
            if contains_forbidden(text):
                errors.append(f"forbidden source substring in details string {text[:80]!r}")
    # Entry-level checks: bounds, uniqueness, bucketed dHash dedup, sha256 dedup.
    ids = [e["id"] for e in entries]
    if len(set(ids)) != len(ids):
        errors.append("duplicate ids")
    seen_sha: set[str] = set()
    buckets: list[dict[int, list[tuple[int, str]]]] = [{}, {}, {}, {}]
    dup_count = 0
    for e in entries:
        sh = shards[e["shard_id"]] if e["shard_id"] < len(shards) else None
        if sh is None or e["detail_index"] >= sh["entry_count"]:
            errors.append(f"{e['id']}: detail_index out of range")
            continue
        offset = sum(int(s["entry_count"]) for s in shards[: e["shard_id"]]) + e["detail_index"]
        if offset >= len(all_details):
            errors.append(f"{e['id']}: details record missing")
            continue
        d = all_details[offset][1]
        if d["sha256"] in seen_sha:
            errors.append(f"{e['id']}: duplicate master sha256")
        seen_sha.add(d["sha256"])
        dh = int(d["dhash64"])
        found = None
        for k in range(4):
            cv = (dh >> (16 * k)) & 0xFFFF
            for v in (cv, *(cv ^ (1 << b) for b in range(16))):
                for other, oid in buckets[k].get(v, ()):
                    if v2_hamming(other, dh) <= V2_DEDUP_MAX_HAMMING:
                        found = oid
                        break
                if found:
                    break
            if found:
                break
        if found:
            errors.append(f"{e['id']}: dHash near-duplicate of {found} (Hamming <= {V2_DEDUP_MAX_HAMMING})")
            dup_count += 1
        for k in range(4):
            cv = (dh >> (16 * k)) & 0xFFFF
            buckets[k].setdefault(cv, []).append((dh, e["id"]))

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

    print(f"Verified v2 {out_dir}: {len(entries)} entries, index_lz4={len(index_lz4)}B, index_raw={manifest.get('index_raw_bytes')}B, details_lz4={details_lz4_total}B")
    print(f"  resolution: {dict(sorted(by_res.items()))}")
    print(f"  aspect: {dict(sorted(by_aspect.items()))}")
    print(f"  source: {dict(sorted(by_source.items()))}")
    print(f"  license: {dict(sorted(by_license.items()))}")
    if errors:
        print(f"\nFAIL ({len(errors)} error(s)):", file=sys.stderr)
        for err in errors[:40]:
            print(f"  - {err}", file=sys.stderr)
        return 1
    print(f"PASS: schema={V2_SCHEMA}, revision={manifest['revision']}, digest={expected_digest}, duplicates={dup_count}")
    return 0


def run_v2_refresh(out_dir: Path, generated_at: str, target: int, skip_sources: set[str] | None = None) -> int:
    skip = {s.lower() for s in (skip_sources or set())}
    with tempfile.TemporaryDirectory(prefix="bp-catalog-v2-") as tmp:
        tmp_dir = Path(tmp)
        state = V2State(tmp_dir)
        collectors: list[tuple[str, Any]] = [
            ("wikimedia", lambda: v2_collect_wikimedia()),
            ("wikimedia_cc0", lambda: v2_collect_wikimedia(supplement=True)),
            ("cleveland", lambda: v2_collect_cleveland()),
            ("nga", lambda: v2_collect_nga(tmp_dir)),
            ("smk", lambda: v2_collect_smk()),
            ("wellcome", lambda: v2_collect_wellcome()),
            ("aic", lambda: v2_collect_aic()),
            ("esa", lambda: v2_collect_esa()),
            ("nasa", lambda: v2_collect_nasa()),
            ("met", lambda: v2_collect_met()),
        ]
        active = [(name, fn) for name, fn in collectors if name not in skip]
        for name in skip:
            print(f"[v2] skipping source {name}", flush=True)
        # Phase 1: metadata scans in parallel (each collector paces its own hosts).
        raw_results: dict[str, list[dict[str, Any]]] = {}
        with cf.ThreadPoolExecutor(max(1, len(active))) as ex:
            futs = {ex.submit(fn): name for name, fn in active}
            for fut in cf.as_completed(futs):
                name = futs[fut]
                try:
                    raw_results[name] = fut.result()
                except Exception as exc:
                    print(f"  [warn] collector {name} failed: {exc}", flush=True)
                    raw_results[name] = []
        # Deduplicate candidate master URLs across collectors, preserving collector order.
        order = [name for name, _ in active if name in raw_results]
        seen_masters: set[str] = set()
        groups: dict[str, list[dict[str, Any]]] = {}
        for name in order:
            kept = []
            for c in raw_results[name]:
                if c["master_url"] in seen_masters:
                    continue
                seen_masters.add(c["master_url"])
                kept.append(c)
            groups[name] = kept
        # Merge the two Wikimedia pools into one task so CDN concurrency stays capped at 8.
        wm_group = groups.get("wikimedia", []) + groups.pop("wikimedia_cc0", [])
        if wm_group:
            groups["wikimedia"] = wm_group
        # Phase 2: bounded downloads in parallel across hosts (Wikimedia CDN capped at 8).
        with cf.ThreadPoolExecutor(max(1, len(groups))) as ex:
            futs = {}
            for name, cands in groups.items():
                if not cands:
                    continue
                workers = 8 if name.startswith("wikimedia") else (6 if name == "met" else 10)
                futs[ex.submit(v2_run_candidates, state, cands, workers, name)] = name
            for fut in cf.as_completed(futs):
                fut.result()
        print(f"\n[v2] Accepted {len(state.entries)} entries (target {target}); rejected={state.rejected}", flush=True)
        if len(state.entries) < 5000:
            print(f"FAIL: v2 accepted {len(state.entries)} < required 5000", file=sys.stderr)
            return 1
        summary = v2_build_catalog(state, out_dir, generated_at)
        print(f"[v2] Wrote {out_dir}: entries={summary['entry_count']} index_lz4={summary['index_lz4_bytes']}B index_raw={summary['index_raw_bytes']}B details_lz4={summary['details_lz4_bytes']}B details_raw={summary['details_raw_bytes']}B", flush=True)
        print(f"[v2] Report: {json.dumps(summary['report']['by_resolution'])} {json.dumps(summary['report']['by_aspect'])}")
    return verify_v2(out_dir)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Curate and verify Rastra catalog/v1/index.json and catalog/v2/")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--refresh", action="store_true", help="Fetch, verify, hash, and write catalog/v1/index.json (default)")
    mode.add_argument("--verify", action="store_true", help="Offline validation of existing catalog/v1/index.json or catalog/v2 with --v2")
    parser.add_argument("--v2", action="store_true", help="Catalog v2 mode (rastra.catalog.v2): curate catalog/v2 with --v2 or verify with --v2 --verify")
    parser.add_argument("--v2-dir", type=Path, default=V2_DEFAULT_DIR, help="Catalog v2 output directory")
    parser.add_argument("--v2-target", type=int, default=V2_TARGET_ENTRIES, help="Catalog v2 target entry count (5000..10000)")
    parser.add_argument("--skip-v2-sources", default="", help="Comma-separated v2 collectors to skip (wikimedia,cleveland,nga,smk,wellcome,aic,esa,nasa,met)")
    parser.add_argument("--index", type=Path, default=DEFAULT_INDEX_PATH, help="Path to index.json")
    parser.add_argument("--generated-at", default=None, help="Deterministic ISO-8601 timestamp")
    args = parser.parse_args(argv)

    if args.v2:
        if args.verify:
            return verify_v2(args.v2_dir)
        generated_at = args.generated_at or "2026-12-26T00:00:00Z"
        skip = {s.strip() for s in args.skip_v2_sources.split(",") if s.strip()}
        return run_v2_refresh(args.v2_dir, generated_at, args.v2_target, skip)
    if args.verify:
        return verify_index(args.index)
    return run_refresh(args.index, args.generated_at or DEFAULT_GENERATED_AT)


if __name__ == "__main__":
    raise SystemExit(main())
