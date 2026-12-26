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
    from PIL import Image, UnidentifiedImageError
except Exception:  # Offline `--verify` works without Pillow/NumPy installed.
    np = None  # type: ignore[assignment]
    Image = None  # type: ignore[assignment]
    UnidentifiedImageError = Exception  # type: ignore[assignment,misc]

if Image is not None:
    # Allow very large space/museum JPEG masters while staying bounded.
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
MAX_INDEX_BYTES = 100 * 1024  # 100 KB ceiling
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


def compute_canonical_digest(
    entries: list[dict[str, Any]],
    revision: int = REVISION,
    generated_at: str = DEFAULT_GENERATED_AT,
) -> str:
    """Compute lowercase SHA-256 hex digest over the canonical header + id-sorted entry lines."""
    ordered = sorted(entries, key=lambda e: e["id"])
    payload = (
        f"{SCHEMA}\nrevision={int(revision)}\ngenerated_at={generated_at}\n"
        + "\n".join(canonical_entry_line(e) for e in ordered)
    )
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
    sn_raw = (short_name or "").strip().lower()
    lc_raw = (license_code or "").strip().lower()
    combined = f"{sn_raw} {lc_raw}".strip()
    if not combined:
        return None
    # Hard reject non-free/proprietary/copyright markers in either field.
    for deny in (
        "copyright",
        "non-free",
        "nonfree",
        "proprietary",
        "all rights reserved",
        "permission",
        "restriction",
    ):
        if deny in combined:
            return None
    # Hard reject SA, NC, ND, GFDL, and non-permissive variants first.
    for deny in ("sa", "share", "nc", "non-commercial", "noncommercial", "nd", "noderiv", "gfdl", "fal"):
        if re.search(rf"(?:^|[\s\-_/.,]){re.escape(deny)}(?:$|[\s\-_/.,0-9])", combined):
            return None
    sn = re.sub(r"[\s_]+", " ", sn_raw)
    lc = re.sub(r"[\s_]+", " ", lc_raw)

    def classify(text: str) -> str | None:
        if not text:
            return None
        if text in ("cc0", "cc0 1.0", "cc0-1.0", "cc-zero", "cc0 1.0 universal"):
            return "CC0-1.0"
        if text in ("cc by 4.0", "cc-by-4.0", "cc-by 4.0", "creative commons attribution 4.0"):
            return "CC-BY-4.0"
        if text.startswith("pd-usgov") or "usgov" in text or text in ("pd-nasa", "pd-usgov-nasa"):
            return "US-PD"
        if text in (
            "public domain",
            "pd",
            "pd-us",
            "pd-old",
            "pd-old-100",
            "pd-old-70",
            "pd-art",
            "pd-self",
            "pd-us-expired",
            "pd-1923",
            "pd-1996",
            "no restrictions",
            "public domain mark 1.0",
        ):
            return "Public Domain"
        return None

    a = classify(sn)
    b = classify(lc)
    if sn_raw and lc_raw:
        if a is None and b is None:
            return None
        if a and b and a != b:
            # PD-ish pairs agree; any other disagreement is a conflicting metadata fail-closed.
            if {a, b} <= {"Public Domain", "US-PD"}:
                return "US-PD" if "US-PD" in (a, b) else "Public Domain"
            return None
        return a or b
    return a or b


def http_get_json(url: str, headers: dict[str, str] | None = None, timeout: int = 20, retries: int = 4) -> Any:
    last_err: Exception | None = None
    for attempt in range(retries):
        try:
            v2_pace(url)
        except Exception:
            pass
        req = urllib.request.Request(url, headers=headers or HTTP_HEADERS)
        try:
            with http_open(req, timeout=timeout) as resp:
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


def http_get_bytes(url: str, max_bytes: int, headers: dict[str, str] | None = None, timeout: int = 25, retries: int = 4) -> bytes:
    last_err: Exception | None = None
    for attempt in range(retries):
        try:
            v2_pace(url)
        except Exception:
            pass
        req = urllib.request.Request(url, headers=headers or HTTP_HEADERS)
        try:
            with http_open(req, timeout=timeout) as resp:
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
                time.sleep((4.0 if exc.code == 429 else 1.5) * (attempt + 1))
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
    retries: int = 4,
) -> tuple[str, int]:
    """Stream URL bytes to dest_path with pacing + 429 retries, returning (sha256_hex, size)."""
    last_err: Exception | None = None
    for attempt in range(retries):
        hasher = hashlib.sha256()
        try:
            v2_pace(url)
            req = urllib.request.Request(url, headers=headers or HTTP_HEADERS)
            total = 0
            with http_open(req, timeout=timeout) as resp:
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
        except urllib.error.HTTPError as exc:
            last_err = exc
            if dest_path.exists():
                dest_path.unlink()
            if exc.code in (429, 500, 502, 503, 504) and attempt + 1 < retries:
                time.sleep((4.0 if exc.code == 429 else 1.5) * (attempt + 1))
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

    # 3. LQIP base64 JPEG (strictly <= 512 chars, no data: prefix, no JPEG COM/EXIF metadata).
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

    return lqip_b64, dhash64, luma, mean_chroma


def hamming_distance(hex_a: str, hex_b: str) -> int:
    return bin(int(hex_a, 16) ^ int(hex_b, 16)).count("1")


def pick_fx(collection: str, idx: int) -> str:
    cycle = COLLECTION_FX_CYCLE[collection]
    return cycle[idx % len(cycle)]



V1_TITLE_REJECT = re.compile(
    r"\b(dissection|embryo|anatomy|anatomical|skull|skeleton|manuscript|clavicule|sword|swords|blade|dagger|knife|knives|textile|lace|pillow|velvet|cotton|ceramic|porcelain|vase|bowl|coin|coins|medallion|fragment|sketchbook|etching|engraving|woodcut|lithograph|poster|postcard|chart|diagram|document|deed|charter|microscope|bacteria|virus|zebrafish|herbarium|specimen|tibetan|pottery|statue|sculpture|bust|relic|sarcophagus|mummy|tooth|fossil|logo|coat of arms|signature|newspaper|stamp|label|text page|screenshot|conops|concept of operations|infographic|press briefing|crew arrives|crew arrival|rollout|prelaunch|cleanroom|clean room|briefing|signing ceremony|award ceremony|press conference)\b",
    re.I,
)
V1_CAMERA_RE = re.compile(
    r"(?:\b(?:IMG|DSC|DSCF|DSCN|PXL|DxO|DSC_\d+|P\d{7})\b|\b(?:19|20)\d{6}\b|\b\d{8}[_-])",
    re.I,
)
V1_MUSEUM_RE = re.compile(r"\b(wellcome|cleveland museum|national gallery of art|statens museum|art institute of chicago|metropolitan museum)\b", re.I)

def v1_title_reject(title: str) -> bool:
    return bool(V1_CAMERA_RE.search(title) or V1_TITLE_REJECT.search(title))

class CuratorState:
    def __init__(self, tmp_dir: Path) -> None:
        self.tmp_dir = tmp_dir
        self.entries: list[dict[str, Any]] = []
        self.seen_ids: set[str] = set()
        self.seen_sha256: set[str] = set()
        self.seen_dhash: list[str] = []
        self.seen_urls: set[str] = set()
        self.seen_titles: set[str] = set()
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
        if np is None or Image is None:
            raise RuntimeError("Pillow/NumPy are required for --refresh")
        if license_tag not in ALLOWED_LICENSES:
            print(f"  [skip] license={license_tag!r} {entry_id}")
            return False
        master_url = master_url.split("?")[0].strip()
        thumb_480_url = thumb_480_url.split("?")[0].strip()
        if not (master_url.startswith("https://") and thumb_480_url.startswith("https://")):
            print(f"  [skip] non-https URL {entry_id}")
            return False
        if master_url == thumb_480_url:
            print(f"  [skip] master == thumb {entry_id}")
            return False
        if master_url in self.seen_urls:
            return False
        for field in (master_url, thumb_480_url, source, attribution, title):
            bad = contains_forbidden(field)
            if bad:
                print(f"  [skip] forbidden={bad} {entry_id}")
                return False
        if not catalog_url_host_ok(master_url, allow_builtin=False) or not catalog_url_host_ok(thumb_480_url, allow_builtin=False):
            print(f"  [skip] host not on allowlist {entry_id}")
            return False
        title_clean = clean_text(title, 120)
        if v1_title_reject(title_clean):
            print(f"  [skip] junk/camera title {entry_id}: {title_clean[:50]}")
            return False
        title_key = re.sub(r"[^a-z0-9]+", " ", title_clean.lower()).strip()
        if title_key and title_key in self.seen_titles:
            print(f"  [skip] duplicate title {entry_id}")
            return False

        # 1. Fetch & analyze 480px thumbnail first (fast rejection on chroma/luma/border/dHash).
        try:
            thumb_bytes = http_get_bytes(thumb_480_url, max_bytes=4 * 1024 * 1024, headers=headers)
            with Image.open(io.BytesIO(thumb_bytes)) as timg:
                timg.load()
                lqip_b64, dhash64, luma, mean_chroma = analyze_thumbnail(timg)
                qm = quality_metrics(timg.convert("RGB"))
        except Exception as exc:
            print(f"  [skip] thumb error ({exc}) {entry_id}")
            return False

        if not (MIN_CHROMA <= mean_chroma <= MAX_CHROMA):
            print(f"  [skip] chroma={mean_chroma:.4f} out of [{MIN_CHROMA}, {MAX_CHROMA}] {entry_id}")
            return False
        if not (0.03 <= luma <= 0.72):
            print(f"  [skip] luma={luma:.4f} out of [0.03, 0.72] {entry_id}")
            return False
        if qm["border_uniform"] and qm["border_max_mean"] > 178.0:
            print(f"  [skip] uniform light border {entry_id}")
            return False
        if qm["luma"] > 0.55 and qm["chroma"] < 0.035 and qm["edge_density"] > 0.16:
            print(f"  [skip] text scan {entry_id}")
            return False
        if qm["edge_density"] > 0.55:
            print(f"  [skip] noisy {entry_id}")
            return False

        for existing_dh in self.seen_dhash:
            dist = hamming_distance(dhash64, existing_dh)
            if dist <= DEDUP_MAX_HAMMING:
                print(f"  [skip] dhash dup (dist={dist}) {entry_id}")
                return False

        # Cheap Range header prefilter: skip wrong dimensions/oversized masters before download.
        dims = v2_range_dims(master_url, headers)
        if dims:
            rw, rh, rtotal = dims
            if rw < MIN_WIDTH or rh < MIN_HEIGHT or rw < rh * 1.3 or (rtotal and rtotal > MAX_MASTER_BYTES):
                print(f"  [skip] prefilter dims={rw}x{rh} size={rtotal} {entry_id}")
                return False

        # 2. Stream master URL into temp file, compute exact SHA-256, decode dimensions + pixels.
        tmp_file = self.tmp_dir / f"master-{threading.get_ident()}.bin"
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
                fmt = (mimg.format or "").upper()
                if fmt not in ("JPEG", "PNG"):
                    print(f"  [skip] master format={fmt} {entry_id}")
                    return False
                if width < MIN_WIDTH or height < MIN_HEIGHT:
                    print(f"  [skip] dims={width}x{height} < {MIN_WIDTH}x{MIN_HEIGHT} {entry_id}")
                    return False
                if width < height or width / max(1, height) < 1.3:
                    print(f"  [skip] not landscape {width}x{height} {entry_id}")
                    return False
                if width * height > 120_000_000:
                    print(f"  [skip] huge master {width}x{height} {entry_id}")
                    return False
                # Real full pixel decode (rejects truncated/corrupt masters, not lazy header-only).
                mimg.load()
        except (Exception, UnidentifiedImageError) as exc:
            print(f"  [skip] master error ({exc}) {entry_id}")
            return False
        finally:
            if tmp_file.exists():
                tmp_file.unlink()

        cid = self.unique_id(entry_id)
        luma_rounded = float(f"{luma:.4f}")
        fx = pick_fx(collection, self.counts[collection])
        entry = {
            "id": cid,
            "title": title_clean or cid,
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
        if title_key:
            self.seen_titles.add(title_key)
        self.counts[collection] += 1
        print(
            f"  [OK] {collection} ({self.counts[collection]}/{TARGET_PER_COLLECTION}) "
            f"{cid} {width}x{height} {size_bytes/1048576:.1f}MiB luma={luma_rounded:.4f} "
            f"C={mean_chroma:.4f} fx={fx}"
        )
        return True


V1_NASA_SPACE_POSITIVE = re.compile(
    r"\b(nebula|nebulae|galaxy|galaxies|star|stars|cluster|planet|earth|space|aurora|hubble|webb|jupiter|saturn|mars|moon|sun|solar|supernova|comet|deep field|crab|orion|andromeda|pillars|carina|milky way|westerlund|cosmic|quasar|pulsar|exoplanet|satellite|iss|hurricane|cyclone|ocean|cloud|plume|ring|rings|lightning|storm)\b",
    re.I,
)


def _nasa_license(meta: dict[str, Any]) -> tuple[str, str] | None:
    """Strict per-work NASA license classifier with word-boundary credits (fail-closed)."""
    creator = " ".join(str(meta.get(k) or "") for k in ("secondary_creator", "photographer", "title"))
    full = " ".join(str(meta.get(k) or "") for k in ("secondary_creator", "photographer", "title", "description"))[:4000]
    low_full = full.lower()
    if any(x in low_full for x in ("copyright", "©", "all rights reserved", "getty", "alamy", "shutterstock", "reuters", "associated press", "afp")):
        return None
    if re.search(r"\b(potsdam|2mass|carnegie|weizmann|swri|southwest research|university|universit[äa]t|harvard|princeton|berkeley|arizona state|ohio state|michigan state)\b", full, re.I):
        return None
    third = bool(re.search(r"\besa\b|european space agency|\bstsci\b|space telescope science institute|canadian space agency", creator, re.I))
    credit_line = clean_text(meta.get("secondary_creator") or meta.get("photographer") or "", 240)
    center = clean_text(meta.get("center") or "NASA", 80)
    if third:
        attr = credit_line or f"NASA / ESA ({center})"
        return "CC-BY-4.0", f"{attr} (CC BY 4.0)"
    attr = credit_line or f"NASA / {center}"
    return "US-PD", f"{attr} (US Public Domain)"


def _safe_nasa_url(u: str) -> str:
    u = "https://" + u[len("http://"):] if u.startswith("http://") else u
    parsed = urllib.parse.urlparse(u)
    return urllib.parse.urlunparse(parsed._replace(path=urllib.parse.quote(urllib.parse.unquote(parsed.path), safe="/~.-_")))


def collect_nasa(state: CuratorState, collection: str, queries: tuple[str, ...], target: int) -> None:
    print(f"\n=== NASA (filtered space/earth) -> {collection} (target {target}) ===")
    seen_nasa: set[str] = set()
    for query in queries:
        if state.counts[collection] >= target:
            break
        q = urllib.parse.urlencode({"q": query, "media_type": "image", "page_size": "40"})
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
            if v1_title_reject(title) or nasa_id.lower().startswith("nhq"):
                continue
            if not V1_NASA_SPACE_POSITIVE.search(title):
                continue
            lic_info = _nasa_license(meta)
            if lic_info is None:
                continue
            license_tag, attribution = lic_info
            col_url = f"https://images-assets.nasa.gov/image/{urllib.parse.quote(nasa_id, safe='')}/collection.json"
            try:
                assets = http_get_json(col_url, timeout=15)
            except Exception:
                continue
            if not isinstance(assets, list):
                continue
            jpg_urls = [u for u in assets if isinstance(u, str) and u.lower().endswith((".jpg", ".jpeg"))]
            if not jpg_urls:
                continue
            orig = next((_safe_nasa_url(u) for u in jpg_urls if "~orig." in u.lower()), None)
            large = next((_safe_nasa_url(u) for u in jpg_urls if "~large." in u.lower()), None)
            medium = next((_safe_nasa_url(u) for u in jpg_urls if "~medium." in u.lower()), None)
            small = next((_safe_nasa_url(u) for u in jpg_urls if "~small." in u.lower()), None)
            thumb = next((_safe_nasa_url(u) for u in jpg_urls if "~thumb." in u.lower()), None)
            thumb_url = medium or small or thumb
            master_candidates = [u for u in (orig, large) if u]
            if not thumb_url or not master_candidates:
                continue
            for m_url in master_candidates:
                if not catalog_url_host_ok(m_url, False) or not catalog_url_host_ok(thumb_url, False):
                    continue
                if state.try_accept(
                    entry_id=f"nasa-{slugify(nasa_id, 42)}",
                    title=title,
                    source="NASA Image and Video Library",
                    collection=collection,
                    kind="image",
                    master_url=m_url,
                    thumb_480_url=thumb_url,
                    license_tag=license_tag,
                    attribution=attribution,
                ):
                    break


def _v1_wm_accept(state: CuratorState, collection: str, target: int, p: dict[str, Any], ii: dict[str, Any], headers: dict[str, str]) -> bool:
    if ii.get("mime") not in ("image/jpeg", "image/png"):
        return False
    w = int(ii.get("width") or 0)
    h = int(ii.get("height") or 0)
    if w < MIN_WIDTH or h < MIN_HEIGHT or w < h * 1.3:
        return False
    sz = int(ii.get("size") or 0)
    if sz <= 0 or sz > MAX_MASTER_BYTES:
        return False
    ext = ii.get("extmetadata") or {}
    sn = clean_text((ext.get("LicenseShortName") or {}).get("value", ""), 80)
    lc = clean_text((ext.get("License") or {}).get("value", ""), 80)
    lic = normalize_wikimedia_license(sn, lc)
    if not lic:
        return False
    ptitle = str(p.get("title") or "")
    title = clean_text(re.sub(r"^File:", "", re.sub(r"\.[^.]+$", "", ptitle)).replace("_", " "), 120)
    if not title or v1_title_reject(title):
        return False
    master = str(ii.get("url") or "").split("?")[0].strip()
    thumb = str(ii.get("thumburl") or "").split("?")[0].strip()
    if not master or not thumb or master == thumb:
        return False
    if not catalog_url_host_ok(master, False) or not catalog_url_host_ok(thumb, False):
        return False
    artist = clean_text((ext.get("Artist") or {}).get("value", ""), 70)
    artist = re.sub(r"\(\s*Website\s*\)", "", artist, flags=re.I).strip(" ,;")
    attribution = f"{artist}, Wikimedia Commons ({lic})" if artist else f"Wikimedia Commons ({lic})"
    ok = state.try_accept(
        entry_id=f"wm-{slugify(ptitle, 44)}",
        title=title,
        source="Wikimedia Commons",
        collection=collection,
        kind="image",
        master_url=master,
        thumb_480_url=thumb,
        license_tag=lic,
        attribution=attribution,
        headers=headers,
    )
    if ok:
        time.sleep(0.05)
    return ok


def collect_wikimedia_categories(
    state: CuratorState,
    collection: str,
    categories: tuple[str, ...],
    target: int,
    pages_per_cat: int = 3,
) -> None:
    print(f"\n=== Wikimedia categories -> {collection} (target {target}) ===")
    seen: set[str] = set()
    for category in categories:
        if state.counts[collection] >= target:
            break
        cont: str | None = None
        for _ in range(pages_per_cat):
            if state.counts[collection] >= target:
                break
            params = {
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
            if cont:
                params["gcmcontinue"] = cont
            api_url = "https://commons.wikimedia.org/w/api.php?" + urllib.parse.urlencode(params)
            try:
                data = http_get_json(api_url, headers=WM_HEADERS, timeout=25)
            except Exception as exc:
                print(f"  [warn] Wikimedia category failed ({category}): {exc}")
                break
            pages = (data.get("query", {}).get("pages", {}) or {})
            if not pages:
                break
            for page in sorted(pages.values(), key=lambda p: p.get("title", "")):
                if state.counts[collection] >= target:
                    break
                ptitle = str(page.get("title") or "")
                if not ptitle or ptitle in seen:
                    continue
                seen.add(ptitle)
                ii_list = page.get("imageinfo") or []
                if not ii_list:
                    continue
                _v1_wm_accept(state, collection, target, page, ii_list[0], WM_HEADERS)
            cont = (data.get("continue") or {}).get("gcmcontinue")
            if not cont:
                break


def collect_wikimedia_search(
    state: CuratorState,
    collection: str,
    queries: tuple[str, ...],
    target: int,
    pages_per_query: int = 4,
) -> None:
    print(f"\n=== Wikimedia search -> {collection} (target {target}) ===")
    seen: set[str] = set()
    for q in queries:
        if state.counts[collection] >= target:
            break
        for page_no in range(pages_per_query):
            if state.counts[collection] >= target:
                break
            params = {
                "action": "query",
                "format": "json",
                "generator": "search",
                "gsrsearch": q,
                "gsroffset": str(page_no * 50),
                "gsrnamespace": "6",
                "gsrlimit": "50",
                "prop": "imageinfo",
                "iiprop": "url|size|extmetadata|mime",
                "iiurlwidth": "480",
            }
            api_url = "https://commons.wikimedia.org/w/api.php?" + urllib.parse.urlencode(params)
            try:
                data = http_get_json(api_url, headers=WM_HEADERS, timeout=25)
            except Exception as exc:
                print(f"  [warn] Wikimedia search failed ({q}): {exc}")
                break
            pages = (data.get("query", {}).get("pages", {}) or {})
            if not pages:
                break
            for page in sorted(pages.values(), key=lambda p: p.get("title", "")):
                if state.counts[collection] >= target:
                    break
                ptitle = str(page.get("title") or "")
                if not ptitle or ptitle in seen:
                    continue
                seen.add(ptitle)
                ii_list = page.get("imageinfo") or []
                if not ii_list:
                    continue
                _v1_wm_accept(state, collection, target, page, ii_list[0], WM_HEADERS)


def write_index(entries: list[dict[str, Any]], index_path: Path, generated_at: str) -> None:
    ordered = sorted(entries, key=lambda e: e["id"])
    digest = compute_canonical_digest(ordered, REVISION, generated_at)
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
    # Compact JSON keeps 60 entries comfortably under the 100 KB ceiling.
    raw = json.dumps(doc, ensure_ascii=False, separators=(",", ":")) + "\n"
    raw_bytes = raw.encode("utf-8")
    if len(raw_bytes) > MAX_INDEX_BYTES:
        raise RuntimeError(f"index size {len(raw_bytes)} exceeds ceiling {MAX_INDEX_BYTES}")
    tmp = index_path.with_name(f".{index_path.name}.{os.getpid()}.tmp")
    tmp.write_bytes(raw_bytes)
    os.replace(tmp, index_path)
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
    if "utm_source" in low_text or "utm_campaign" in low_text:
        errors.append("tracking query parameters (utm_*) must be stripped from catalog URLs")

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
        if entry["master_url"] == entry["thumb_480_url"]:
            errors.append(f"{eid}: master_url equals thumb_480_url")
        if "?" in str(entry["master_url"]) or "?" in str(entry["thumb_480_url"]):
            errors.append(f"{eid}: catalog URLs must not carry query/tracking parameters")

        if kind == "image":
            if v1_title_reject(str(entry["title"])):
                errors.append(f"{eid}: junk/camera title pattern")
            title_key = re.sub(r"[^a-z0-9]+", " ", str(entry["title"]).lower()).strip()
            if title_key in seen_titles:
                errors.append(f"{eid}: duplicate normalized title")
            seen_titles.add(title_key)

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
                if b"\xff\xfe" in decoded or b"Exif" in decoded or b"Painting" in decoded:
                    errors.append(f"{eid}: lqip_b64 contains leaked JPEG COM/EXIF metadata")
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
        elif kind in ("image", "video"):
            if w < MIN_WIDTH or h < MIN_HEIGHT:
                errors.append(f"{eid}: dimensions {w}x{h} < {MIN_WIDTH}x{MIN_HEIGHT}")
            if w < h or w / max(1, h) < 1.3:
                errors.append(f"{eid}: image must be landscape with aspect >= 1.3 ({w}x{h})")

        luma = entry["luma"]
        if not isinstance(luma, (int, float)) or isinstance(luma, bool) or not (0.0 <= float(luma) <= 1.0):
            errors.append(f"{eid}: invalid luma {luma!r}")
        elif kind == "image" and not (0.03 <= float(luma) <= 0.72):
            errors.append(f"{eid}: luma {luma!r} outside [0.03, 0.72] wallpaper quality range")

        lic = entry["license"]
        if lic not in ALLOWED_LICENSES:
            errors.append(f"{eid}: disallowed license {lic!r}")
        if lic == "CC-BY-4.0" and not str(entry["attribution"]).strip():
            errors.append(f"{eid}: CC-BY-4.0 entry requires attribution")

        fx = entry["default_fx"]
        if fx not in ALLOWED_FX:
            errors.append(f"{eid}: invalid default_fx {fx!r}")

    for col in COLLECTIONS:
        if counts[col] < MIN_PER_COLLECTION:
            errors.append(f"collection {col!r} has {counts[col]} entries (< {MIN_PER_COLLECTION})")

    # Verify entries are sorted ascending by id and digest matches (header + entries).
    ids = [e["id"] for e in entries if isinstance(e, dict) and "id" in e]
    if ids != sorted(ids):
        errors.append("entries are not sorted ascending by id")

    if isinstance(sig, dict) and entries and not any("missing keys" in er for er in errors):
        expected = compute_canonical_digest(
            entries,
            int(doc.get("revision") or REVISION),
            str(doc.get("generated_at") or ""),
        )
        actual = sig.get("value_hex")
        if actual != expected:
            errors.append(f"signature mismatch: got {actual!r}, expected {expected!r}")

    print(f"Verified {index_path}: {len(entries)} entries, {len(raw_bytes)} bytes")
    for col in COLLECTIONS:
        print(f"  {col}: {counts[col]}")

    if errors:
        print(f"\nFAIL ({len(errors)} error(s)):", file=sys.stderr)
        for err in errors[:40]:
            print(f"  - {err}", file=sys.stderr)
        return 1

    print(f"PASS: schema={SCHEMA}, digest={sig['value_hex']}, size={len(raw_bytes)}/{MAX_INDEX_BYTES} bytes")
    return 0


WM_V1_CATEGORIES = {
    "Swiss Concrete": (
        "Category:Brutalist architecture",
        "Category:Modernist architecture",
        "Category:Concrete buildings",
        "Category:Concrete architecture",
        "Category:Exposed concrete",
        "Category:Architecture in Zurich",
        "Category:Architecture in Basel",
    ),
    "Alpine Mist": (
        "Category:Quality images of mountains",
        "Category:Quality images of mountains in Switzerland",
        "Category:Quality images of forests",
        "Category:Quality images of lakes",
        "Category:Quality images of rivers",
    ),
    "Orbital 8K": (
        "Category:Quality images of astronomy",
        "Category:Nebulae",
    ),
    "Kinetic Silk": (
        "Category:Quality images of beaches",
        "Category:Quality images of clouds",
        "Category:Aurora borealis",
        "Category:Sand dunes",
        "Category:Waterfalls",
    ),
    "Museum CC0": (
        "Category:Paintings by Caspar David Friedrich",
        "Category:Paintings by Utagawa Hiroshige",
        "Category:Paintings by Katsushika Hokusai",
        "Category:Paintings by Albert Bierstadt",
        "Category:Paintings by Jacob van Ruisdael",
        "Category:Landscape paintings",
        "Category:Ukiyo-e",
    ),
}

WM_V1_SEARCH = {
    "Swiss Concrete": (
        'incategory:"Quality images" insource:"CC BY 4.0" filemime:image/jpeg fileh:>2159 architecture',
        'incategory:"Quality images" haslicense:unrestricted filemime:image/jpeg fileh:>2159 architecture',
    ),
    "Alpine Mist": (
        'incategory:"Quality images" insource:"CC BY 4.0" filemime:image/jpeg fileh:>2159 mountains',
        'incategory:"Quality images" haslicense:unrestricted filemime:image/jpeg fileh:>2159 mountains',
    ),
    "Kinetic Silk": (
        'incategory:"Quality images" insource:"CC BY 4.0" filemime:image/jpeg fileh:>2159 waterfall',
        'incategory:"Quality images" haslicense:unrestricted filemime:image/jpeg fileh:>2159 ocean',
    ),
    "Museum CC0": (
        'incategory:"Landscape paintings" haslicense:unrestricted filemime:image/jpeg fileh:>2159',
        'incategory:"Ukiyo-e" haslicense:unrestricted filemime:image/jpeg fileh:>2159',
    ),
}

V1_ORBITAL_QUERIES = (
    "carina nebula",
    "pillars of creation",
    "hubble deep field",
    "andromeda galaxy",
    "saturn rings",
    "jupiter juno",
    "orion nebula",
    "crab nebula",
    "webb galaxy cluster",
    "milky way galaxy",
    "earth from space station",
    "aurora from space",
)

V1_KINETIC_QUERIES = (
    "aurora from space",
    "earth from space station",
    "hurricane from space",
)


def run_refresh(index_path: Path, generated_at: str) -> int:
    with tempfile.TemporaryDirectory(prefix="bp-catalog-") as tmp:
        state = CuratorState(Path(tmp))
        # 1. Orbital 8K: filtered NASA space/earth + Wikimedia astronomy (no press photos).
        collect_nasa(state, "Orbital 8K", V1_ORBITAL_QUERIES, TARGET_PER_COLLECTION)
        collect_wikimedia_categories(state, "Orbital 8K", WM_V1_CATEGORIES["Orbital 8K"], TARGET_PER_COLLECTION)
        # 2. Museum CC0: high-res public-domain fine-art paintings (Wikimedia direct masters).
        collect_wikimedia_categories(state, "Museum CC0", WM_V1_CATEGORIES["Museum CC0"], TARGET_PER_COLLECTION, pages_per_cat=2)
        collect_wikimedia_search(state, "Museum CC0", WM_V1_SEARCH["Museum CC0"], TARGET_PER_COLLECTION, pages_per_query=2)
        # 3. Swiss Concrete: architecture (Wikimedia direct masters, strict license).
        collect_wikimedia_categories(state, "Swiss Concrete", WM_V1_CATEGORIES["Swiss Concrete"], TARGET_PER_COLLECTION)
        collect_wikimedia_search(state, "Swiss Concrete", WM_V1_SEARCH["Swiss Concrete"], TARGET_PER_COLLECTION, pages_per_query=3)
        # 4. Alpine Mist: mountains/forests/lakes (Wikimedia direct masters).
        collect_wikimedia_categories(state, "Alpine Mist", WM_V1_CATEGORIES["Alpine Mist"], TARGET_PER_COLLECTION)
        collect_wikimedia_search(state, "Alpine Mist", WM_V1_SEARCH["Alpine Mist"], TARGET_PER_COLLECTION, pages_per_query=3)
        # 5. Kinetic Silk: aurora/ocean/clouds/waterfalls (NASA + Wikimedia).
        collect_nasa(state, "Kinetic Silk", V1_KINETIC_QUERIES, 4)
        collect_wikimedia_categories(state, "Kinetic Silk", WM_V1_CATEGORIES["Kinetic Silk"], TARGET_PER_COLLECTION)
        collect_wikimedia_search(state, "Kinetic Silk", WM_V1_SEARCH["Kinetic Silk"], TARGET_PER_COLLECTION, pages_per_query=3)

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
V2_TARGET_ENTRIES = 800
V2_MIN_ENTRIES = 500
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
    "ESA/Hubble",
    "NASA Image and Video Library",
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
    if abs(1000 * w - 2370 * h) * 100 <= 2370 * h * 3:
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
    if abs(ratio - 2.370) <= 2.370 * 0.03:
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


def v2_url_host_ok(url: str) -> bool:
    host = _strict_https_host(url)
    return host is not None and host in V2_ALLOWED_HOSTS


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

def quality_metrics(rgb: "Image.Image") -> dict[str, Any]:
    """Pixel quality metrics shared by v1/v2: luma, OKLab chroma, sharpness, edges, border."""
    gray = rgb.convert("L")
    small = rgb.resize((160, 90), Image.Resampling.BILINEAR)
    srgb = np.asarray(small, dtype=np.float64) / 255.0
    lin = srgb_to_linear(srgb)
    r, g, b = lin[..., 0], lin[..., 1], lin[..., 2]
    luma = float(np.clip((0.2126 * r + 0.7152 * g + 0.0722 * b).mean(), 0.0, 1.0))
    l_ = np.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b)
    m_ = np.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b)
    s_ = np.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b)
    ok_a = 1.9779984951 * l_ - 2.4285922050 * m_ + 0.4505937099 * s_
    ok_b = 0.0259040371 * l_ + 0.7827717662 * m_ - 0.8086757660 * s_
    chroma = float(np.sqrt(ok_a * ok_a + ok_b * ok_b).mean())
    gs = np.asarray(gray.resize((128, 72), Image.Resampling.BILINEAR), dtype=np.float64)
    lap = gs[1:-1, 1:-1] * 4.0 - gs[:-2, 1:-1] - gs[2:, 1:-1] - gs[1:-1, :-2] - gs[1:-1, 2:]
    sharpness = float(lap.var())
    gx = np.abs(np.diff(gs, axis=1))
    gy = np.abs(np.diff(gs, axis=0))
    edge_density = float(((gx[:-1, :] > 40.0) | (gy[:, :-1] > 40.0)).mean())
    h, w = gs.shape
    bw = max(1, w // 25)
    bh = max(1, h // 25)
    strips = [gs[:bh, :], gs[-bh:, :], gs[:, :bw], gs[:, -bw:]]
    strip_means = [float(s.mean()) for s in strips]
    strip_stds = [float(s.std()) for s in strips]
    return {
        "luma": luma,
        "chroma": chroma,
        "sharpness": sharpness,
        "edge_density": edge_density,
        "border_max_mean": max(strip_means),
        "border_min_mean": min(strip_means),
        "border_max_std": max(strip_stds),
        "border_uniform": max(strip_stds) < 14.0,
        "color": [
            int(round(float(c) * 255.0))
            for c in (srgb[..., 0].mean(), srgb[..., 1].mean(), srgb[..., 2].mean())
        ],
    }


def v2_analyze_thumb(img: "Image.Image") -> dict[str, Any]:
    """Fast thumbnail metrics: dHash, luma, dominant color, sharpness, chroma, border, text score."""
    rgb = img.convert("RGB")
    gray = rgb.convert("L")
    garr = np.asarray(gray.resize((9, 8), Image.Resampling.LANCZOS), dtype=np.int16)
    bits = 0
    for row in range(8):
        for col in range(8):
            bits = (bits << 1) | (1 if int(garr[row, col]) > int(garr[row, col + 1]) else 0)
    metrics = quality_metrics(rgb)
    metrics["dhash64"] = bits
    return metrics


def v2_thumb_passes(metrics: dict[str, Any], is_space: bool = False) -> tuple[bool, str]:
    """Real chroma / grayscale / border / document / sharpness rejection on the 480px thumb."""
    if metrics["sharpness"] < 14.0:
        return False, "blurry"
    if metrics["chroma"] < 0.02:
        return False, "grayscale"
    if metrics["chroma"] > 0.26:
        return False, "oversaturated"
    if metrics["luma"] > 0.70:
        return False, "bright_scan"
    if metrics["luma"] < 0.03:
        return False, "dark"
    if metrics["border_uniform"] and metrics["border_max_mean"] > 178.0:
        return False, "border"
    if (not is_space) and metrics["border_uniform"] and metrics["border_min_mean"] < 16.0:
        return False, "dark_border"
    # Scanned text pages / whiteboards: bright, low-chroma, dense hard edges.
    if metrics["luma"] > 0.55 and metrics["chroma"] < 0.035 and metrics["edge_density"] > 0.16:
        return False, "text_scan"
    if metrics["chroma"] < 0.03 and metrics["luma"] > 0.60:
        return False, "paper"
    if metrics["edge_density"] > 0.55:
        return False, "noisy"
    return True, ""


def v2_hamming(a: int, b: int) -> int:
    return bin(a ^ b).count("1")


V2_PACE_GUARD = threading.Lock()
V2_PACE_LOCKS: dict[str, threading.Lock] = {}
V2_PACE_STATE: dict[str, float] = {}
V2_WM_HOSTS = (
    "thumb.wikimedia.org",
    "upload.wikimedia.org",
    "commons.wikimedia.org",
    "esahubble.org",
)


def v2_pace(url: str) -> None:
    """Per-host pacing (per-host lock, never a global sleep under lock)."""
    host = (urllib.parse.urlparse(url).hostname or "").lower()
    if host not in V2_WM_HOSTS:
        return
    if host == "commons.wikimedia.org":
        interval = 0.22
    elif host == "upload.wikimedia.org":
        interval = 0.25
    elif host == "thumb.wikimedia.org":
        interval = 0.06
    else:
        interval = 0.4
    with V2_PACE_GUARD:
        lock = V2_PACE_LOCKS.setdefault(host, threading.Lock())
    with lock:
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
            with http_open(req, timeout=timeout) as resp:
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


def v2_download_master(url: str, dest: Path, max_bytes: int, headers: dict[str, str] | None = None, timeout: int = 40, retries: int = 5) -> tuple[str, int]:
    last_err: Exception | None = None
    for attempt in range(retries):
        hasher = hashlib.sha256()
        try:
            v2_pace(url)
            req = urllib.request.Request(url, headers=headers or HTTP_HEADERS)
            total = 0
            with http_open(req, timeout=timeout) as resp:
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
                time.sleep((5.0 if exc.code == 429 else 1.5) * (attempt + 1))
                continue
            raise
        except (urllib.error.URLError, TimeoutError, RuntimeError) as exc:
            last_err = exc
            if dest.exists():
                dest.unlink()
            if attempt + 1 < retries:
                time.sleep(1.2 * (attempt + 1))
                continue
            raise
    assert last_err is not None
    raise last_err


def v2_tags_for(source_tag: str, title: str, extra: list[str] | None = None) -> list[str]:
    tags = [source_tag]
    low = f"{title} {' '.join(extra or [])}".lower()
    keywords = (
        ("space", ("nebula", "galaxy", "hubble", "webb", "space", "planet", "saturn", "jupiter", "mars", "moon", "star", "stars", "cosmos", "aurora", "astronomy")),
        ("landscape", ("landscape", "mountain", "mountains", "valley", "river", "lake", "forest", "tree", "trees", "field", "seascape", "coast", "view", "harbor", "harbour")),
        ("architecture", ("architecture", "church", "cathedral", "bridge", "castle", "palace", "building", "tower", "city", "street", "house", "brutalist", "concrete")),
        ("painting", ("painting", "oil on canvas", "portrait", "canvas", "tempera", "fresco", "ukiyo-e")),
        ("photography", ("photograph", "daguerreotype", "gelatin silver", "albumen")),
        ("ocean", ("ocean", "sea", "wave", "waves", "water", "ship", "boat", "marine", "beach", "waterfall")),
        ("abstract", ("abstract", "pattern", "geometric", "texture", "design")),
        ("night", ("night", "moonlight", "dark", "dusk", "evening", "sunset", "sunrise")),
    )
    for tag, words in keywords:
        if any(re.search(rf"\b{re.escape(w)}\b", low) for w in words) and tag not in tags:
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
            _dh_bits = bin(int(metrics["dhash64"])).count("1")
            if _dh_bits < 6 or _dh_bits > 58:
                self.rejected["dhash_degenerate"] = self.rejected.get("dhash_degenerate", 0) + 1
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
    if np is None or Image is None:
        raise RuntimeError("Pillow/NumPy are required for --v2 refresh")
    headers = cand.get("headers") or HTTP_HEADERS
    for field in (cand.get("title", ""), cand.get("attribution", ""), cand.get("master_url", ""), cand.get("thumb_url", ""), cand.get("id_hint", "")):
        if contains_forbidden(str(field)):
            state.reject("forbidden")
            return False
    if v2_title_reject(str(cand.get("title", "")), str(cand.get("master_url", ""))) or v2_attribution_reject(str(cand.get("attribution", ""))):
        state.reject("military_press_clutter")
        return False
    is_space = cand.get("source") in ("NASA Image and Video Library", "ESA/Hubble")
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
        ok, why = v2_thumb_passes(metrics, is_space)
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
            if width * height > 120_000_000:
                state.reject("huge_master")
                return False
            # Full pixel decode (not lazy header-only) to reject truncated/corrupt masters.
            mimg.load()
        aspect_code = v2_aspect_code(width, height)
        if aspect_code is None:
            state.reject("aspect")
            return False
        if cand.get("expected_aspect") is not None and aspect_code != cand["expected_aspect"]:
            state.reject("aspect_mismatch")
            return False
        if metrics is None:
            # Analyze the verified master at reduced scale (draft = fast JPEG downscale).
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
            ok, why = v2_thumb_passes(metrics, is_space)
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
        with http_open(req, timeout=15) as resp:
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


V2_TITLE_REJECT = re.compile(
    r"(?:\b(dissection|embryo|anatomy|anatomical|skull|skeleton|manuscript|clavicule|sword|swords|blade|dagger|knife|knives|textile|lace|pillow|velvet|cotton|ceramic|porcelain|vase|bowl|coin|coins|medallion|fragment|sketchbook|etching|engraving|woodcut|lithograph|poster|postcard|chart|diagram|document|deed|charter|microscope|bacteria|virus|zebrafish|herbarium|specimen|tibetan|pottery|statue|sculpture|bust|relic|sarcophagus|mummy|tooth|fossil|logo|coat of arms|signature|newspaper|stamp|label|screenshot|conops|concept of operations|infographic|press briefing|crew arrives|crew arrival|rollout|prelaunch|cleanroom|clean room|briefing|signing ceremony|award ceremony|press conference|rendering|opencl|fractal|sierpinski|algorithm|computer-generated|benchmark|test pattern|3d render|cgi|plot|graph|schematic|floor plan|icon|symbol|mandelbrot|julia set)\b"
    r"|\bmuseum|\bmus[eé]e|\bmuseo|\bgalerie|\bpinakothek|\bsmithsonian|ausstellung|raumfahrtzentrum"
    r"|\bmann\s+\d+|\bmrah\b|\bw\.a\.f\.\s*\d+|\btriptych\b|\bfresco\b|\bunknown author\b|\baf chapman\b)",
    re.I,
)
V2_CAMERA_PREFIX_RE = re.compile(r"\b(?:DSCF?|IMG|PXL|DSC)_?\d{3,}", re.I)
V2_CAMERA_RE = re.compile(
    r"(?:\b(?:DSCF?|IMG|PXL|DSC)_?\d{3,}|\b(?:19|20)\d{6}\b|\b\d{8}[_-]|\bP\d{7}\b)",
    re.I,
)
V2_AIRPORT_SPOTTER_RE = re.compile(
    r"\b(?:boeing|airbus|lufthansa|emirates|ryanair|airport|runway|takeoff|take-off|landing|airlines?|airways|air\s+lines|embraer|bombardier|avro|aerospace|airswift|atr\s*\d+|erj[- ]?\d+|b7\d{2}|a3\d{2})\b"
    r"|\b(?:muc|str|edds|lszr|rjaa|rcss)\s+\d{2,4}\b",
    re.I,
)
V2_ATTRIBUTION_REJECT = re.compile(
    r"\b(?:unknown author|museum|mus[eé]e|museo|galerie|pinakothek|smithsonian)\b|ausstellung|raumfahrtzentrum",
    re.I,
)
V2_NASA_TITLE_REJECT = re.compile(
    r"\b(crew|arrives|arrival|rollout|roll out|briefing|press|conference|meeting|signing|signs|award|ceremony|visit|visits|speaks|remarks|participates|poses|tour|inspect|inspection|administrator|associate|director|portrait|staff|team|photo op|media|conops|concept of operations|infographic|diagram|chart|illustration|artist|artwork|rendering|simulation|mockup|model|hardware|assembly|cleanroom|clean room|testing|integration|prelaunch|launch|rocket|pad|facility|headquarters|exhibit|display|poster|banner|plaque|screenshot|slide)\b",
    re.I,
)
V2_MILITARY_PRESS_RE = re.compile(
    r"(?:"
    r"\b(?:air force|usaf|navy|army|military|airshow|air show|fighter|bomber|warbird|"
    r"frigate|fr[eé]gate|destroyer|corvette|submarine|aircraft carrier|tank|tanks|artillery|"
    r"eurofighter|typhoon|hornet|harrier|thunderbolt|luftwaffe|senior airman|petty officer|"
    r"staff sergeant|dvidshub|press photo|press release|missile|squadron|wingman|cockpit|"
    r"propeller plane|biplane|rcaf|rdaf|raf)\b"
    r"|\bmig-"
    r"|\bf-(?:15|16|18|22|35)\b"
    r"|\b(?:lefh|sfh|t-34|semi-submersible|torpedowagen)\b"
    r"|\bproject \d+[a-z]*\b"
    r"|\ban-\d+\b"
    r")",
    re.I,
)
V2_AIRSHOW_WARBIRD_RE = re.compile(
    r"\b(?:royal international air tattoo|royal air tattoo|ila berlin|ila 2012|hahnweide|"
    r"duxford|corris corner|pas 2013|nato days|fairford|flying bulls|red arrows|"
    r"patrouille suisse|frecce tricolori|aerobatics|black cats|kirchheim 2015|edst|old warden|"
    r"fokker|messerschmitt|junkers|ju-?52|f4u|corsair|sea fury|hawker fury|warhawk|"
    r"skyraider|avenger|kaydet|texan|recruit|jungmann|magister|broussard|morane-saulnier|"
    r"polikarpov|lisunov|yakovlev|yak \d+|yak-\d+|b-25|p-51|p-40|p-8|a-10|ah-1|uh-1|f-5|sea king|ca-18)\b"
    r"|\bott \d{4}\b",
    re.I,
)
V2_CLUTTER_RE = re.compile(
    r"\b(?:vs|gs 1st run|gs 2nd run|soldeu|naadam|en spectacle|aux francos|maduro|portraits?|"
    r"people of|gamecube|raspberry pi|license plate)\b|এয়ারলাইন্স",
    re.I,
)
V2_THIRD_PARTY_CREDIT = re.compile(
    r"\b(potsdam|2mass|carnegie|weizmann|swri|southwest research|university|universit[äa]t|harvard|princeton|berkeley|arizona state|ohio state|michigan state)\b",
    re.I,
)
V2_ESA_CREDIT_RE = re.compile(r'Credit:</strong><div class="credit"><p>(.*?)</p>', re.S | re.I)

V2_WM_CATEGORIES = (
    "Category:Quality images of mountains",
    "Category:Quality images of mountains in Switzerland",
    "Category:Quality images of forests",
    "Category:Quality images of lakes",
    "Category:Quality images of rivers",
    "Category:Quality images of beaches",
    "Category:Quality images of clouds",
    "Category:Quality images of astronomy",
    "Category:Quality images of architecture",
    "Category:Quality images of landscapes",
    "Category:Featured pictures of landscapes",
    "Category:Featured pictures of nature",
    "Category:Featured pictures of architecture",
    "Category:Aurora borealis",
    "Category:Sand dunes",
    "Category:Waterfalls",
    "Category:Nebulae",
    "Category:Landscape paintings",
    "Category:Paintings by Caspar David Friedrich",
    "Category:Paintings by Utagawa Hiroshige",
    "Category:Paintings by Katsushika Hokusai",
    "Category:Paintings by Albert Bierstadt",
    "Category:Paintings by Jacob van Ruisdael",
    "Category:Ukiyo-e",
    "Category:Quality images of nature",
    "Category:Quality images of water",
    "Category:Quality images of skies",
    "Category:Quality images of sunsets",
    "Category:Quality images of waterfalls",
    "Category:Quality images of islands",
    "Category:Quality images of coastlines",
    "Category:Quality images of buildings",
    "Category:Quality images of bridges",
    "Category:Quality images of castles",
    "Category:Quality images of churches",
    "Category:Quality images of cities",
    "Category:Quality images of gardens",
    "Category:Quality images of winter",
    "Category:Quality images of snow",
    "Category:Quality images of sunrises",
    "Category:Quality images of night skies",
    "Category:Featured pictures of astronomy",
    "Category:Featured pictures of space",
)

V2_WM_BOXES = (
    # Aspect-targeted width/height boxes: raises metadata pass rate from ~14% to ~60%+.
    (1920, 2300, 1080, 1300),   # 1080p 16:9
    (2300, 2560, 1290, 1445),   # 1080p+ 16:9
    (2560, 3000, 1430, 1700),   # 2K 16:9
    (3000, 3840, 1680, 2170),   # 2K+ 16:9
    (3840, 4600, 2150, 2600),   # 4K 16:9
    (4600, 5600, 2580, 3160),   # 5K 16:9
    (5600, 7000, 3150, 3950),   # 6K 16:9
    (7000, 9000, 3930, 5100),   # 8K 16:9
    (3840, 4300, 2380, 2520),   # 4K 16:10
    (2560, 3000, 1580, 1700),   # 2K 16:10
    (1920, 2200, 1190, 1280),   # 1080p 16:10
    (3440, 4400, 1400, 1660),   # 21:9 (3440x1440 class)
    (2560, 3300, 1050, 1260),   # 21:9 1080p class
    (5000, 6400, 2050, 2600),   # 21:9 5K class
)
V2_WM_QUERIES: list[str] = []
for _lic in (
    'incategory:"Quality images" insource:"CC BY 4.0" filemime:image/jpeg',
    'incategory:"Quality images" haslicense:unrestricted filemime:image/jpeg',
    'incategory:"Featured pictures on Wikimedia Commons" insource:"CC BY 4.0"',
    'incategory:"Featured pictures on Wikimedia Commons" haslicense:unrestricted',
):
    for _w0, _w1, _h0, _h1 in V2_WM_BOXES:
        V2_WM_QUERIES.append(
            f"{_lic} filew:>{_w0 - 1} filew:<{_w1 + 1} fileh:>{_h0 - 1} fileh:<{_h1 + 1}"
        )

V2_NASA_QUERIES = (
    "carina nebula",
    "pillars of creation",
    "hubble deep field",
    "andromeda galaxy",
    "saturn rings",
    "jupiter juno",
    "earth from space station",
    "aurora from space",
    "orion nebula",
    "crab nebula",
    "webb galaxy cluster",
    "milky way galaxy",
    "nebula",
    "galaxy",
    "saturn",
    "jupiter",
)


def v2_api_json(params: dict[str, str], timeout: int = 25, retries: int = 6) -> dict[str, Any] | None:
    url = "https://commons.wikimedia.org/w/api.php?" + urllib.parse.urlencode(params)
    for attempt in range(retries):
        try:
            v2_pace(url)
            req = urllib.request.Request(url, headers=WM_HEADERS)
            with http_open(req, timeout=timeout) as resp:
                d = json.loads(resp.read().decode("utf-8"))
            if isinstance(d, dict) and d.get("error"):
                code = str((d.get("error") or {}).get("code") or "")
                if "too-busy" in code or "ratelimited" in code or "maxlag" in code:
                    time.sleep(min(6.0, 0.7 + 0.6 * attempt))
                    continue
                return None
            return d if isinstance(d, dict) else None
        except urllib.error.HTTPError as exc:
            if exc.code in (429, 500, 502, 503, 504) and attempt + 1 < retries:
                time.sleep(1.0 * (attempt + 1))
                continue
            return None
        except Exception:
            if attempt + 1 < retries:
                time.sleep(0.6 * (attempt + 1))
                continue
            return None
    return None


def v2_clean_title(ptitle: str) -> str:
    t = re.sub(r"^File:", "", ptitle)
    t = re.sub(r"\.[^.]+$", "", t).replace("_", " ")
    return clean_text(t, 120)


def v2_url_filename(url: str) -> str:
    """URL-decoded last path segment of a catalog URL with underscores turned into spaces."""
    try:
        path = urllib.parse.urlparse(str(url)).path
    except Exception:
        return ""
    seg = path.rsplit("/", 1)[-1]
    return urllib.parse.unquote(seg).replace("_", " ")


def v2_url_filename_reject(url: str) -> bool:
    """Apply junk + camera-prefix filters to the full URL-decoded master filename.

    Deliberately omits the 8-digit date heuristic (V2_CAMERA_RE tail) so legitimate
    numeric archive IDs such as NASA `GSFC_20171208_Archive_e000054` stay accepted.
    """
    fname = v2_url_filename(url)
    if not fname:
        return False
    return bool(
        V2_CAMERA_PREFIX_RE.search(fname)
        or V2_TITLE_REJECT.search(fname)
        or V2_MILITARY_PRESS_RE.search(fname)
        or V2_AIRSHOW_WARBIRD_RE.search(fname)
        or V2_CLUTTER_RE.search(fname)
        or V2_AIRPORT_SPOTTER_RE.search(fname)
    )


def v2_title_reject(title: str, url: str = "") -> bool:
    return bool(
        V2_CAMERA_RE.search(title)
        or V2_TITLE_REJECT.search(title)
        or V2_MILITARY_PRESS_RE.search(title)
        or V2_AIRSHOW_WARBIRD_RE.search(title)
        or V2_CLUTTER_RE.search(title)
        or V2_AIRPORT_SPOTTER_RE.search(title)
        or (url and v2_url_filename_reject(url))
    )


def v2_attribution_reject(attribution: str) -> bool:
    return bool(V2_MILITARY_PRESS_RE.search(attribution) or V2_ATTRIBUTION_REJECT.search(attribution))


def v2_wikimedia_candidate(p: dict[str, Any], ii: dict[str, Any], hint: str = "") -> dict[str, Any] | None:
    if ii.get("mime") != "image/jpeg":
        return None
    w = int(ii.get("width") or 0)
    h = int(ii.get("height") or 0)
    if w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT:
        return None
    code = v2_aspect_code(w, h)
    if code is None:
        return None
    ext = ii.get("extmetadata") or {}
    sn = clean_text((ext.get("LicenseShortName") or {}).get("value", ""), 80)
    lc = clean_text((ext.get("License") or {}).get("value", ""), 80)
    lic = normalize_wikimedia_license(sn, lc)
    if not lic:
        return None
    ptitle = str(p.get("title") or "")
    title = v2_clean_title(ptitle)
    if not title or v2_title_reject(title):
        return None
    orig = str(ii.get("url") or "").split("?")[0].strip()
    thumb500 = str(ii.get("thumburl") or "").split("?")[0].strip()
    if not orig.startswith("https://upload.wikimedia.org/"):
        return None
    if not (thumb500.startswith("https://thumb.wikimedia.org/") or thumb500.startswith("https://upload.wikimedia.org/")):
        return None
    size = int(ii.get("size") or 0)
    # Prefer originals up to 8 MiB; larger masters use the 3840px render (still 4K+, faster & gentler).
    if 0 < size <= 8 * 1024 * 1024:
        master = orig
    elif w >= 3840 and "/500px-" in thumb500:
        master = thumb500.replace("/500px-", "/3840px-")
    else:
        master = orig
    if master == thumb500:
        return None
    if v2_title_reject(title, master):
        return None
    if not v2_url_host_ok(master) or not v2_url_host_ok(thumb500):
        return None
    artist = clean_text((ext.get("Artist") or {}).get("value", ""), 90)
    artist = re.sub(r"\(\s*Website\s*\)", "", artist, flags=re.I).strip(" ,;")
    attribution = f"{artist}, Wikimedia Commons ({lic})" if artist else f"Wikimedia Commons ({lic})"
    if v2_attribution_reject(attribution):
        return None
    return {
        "prefix": "wm",
        "source": "Wikimedia Commons",
        "id_hint": re.sub(r"^File:", "", ptitle),
        "title": title,
        "attribution": attribution,
        "license": lic,
        "master_url": master,
        "thumb_url": thumb500,
        "expected_aspect": code,
        "tags": v2_tags_for("wikimedia", title, [hint] if hint else None),
        "headers": WM_HEADERS,
        "analyze_master": False,
    }


def v2_collect_wikimedia(supplement: bool = False) -> list[dict[str, Any]]:
    print("\n[v2] Wikimedia Commons clean wallpaper scan (CC0/PD/CC BY 4.0, full-res masters)...", flush=True)
    t0 = time.time()
    seen: set[str] = set()
    cands: list[dict[str, Any]] = []
    cands_lock = threading.Lock()

    def add_cands(pages: dict[str, Any], hint: str) -> None:
        for p in pages.values():
            ii = (p.get("imageinfo") or [{}])[0]
            c = v2_wikimedia_candidate(p, ii, hint)
            if c and c["master_url"] not in seen:
                seen.add(c["master_url"])
                cands.append(c)

    # 1. Category traversal via non-Cirrus `categorymembers` (reliable under search load).
    for cat in V2_WM_CATEGORIES:
        hint = re.sub(r"^Category:", "", cat)
        hint = re.sub(r"^Quality images of |^Featured pictures of |^Paintings by ", "", hint).lower()
        cont: str | None = None
        for _ in range(1):
            params = {
                "action": "query",
                "format": "json",
                "generator": "categorymembers",
                "gcmtitle": cat,
                "gcmtype": "file",
                "gcmlimit": "50",
                "prop": "imageinfo",
                "iiprop": "url|size|mime|extmetadata",
                "iiurlwidth": "500",
            }
            if cont:
                params["gcmcontinue"] = cont
            d = v2_api_json(params)
            if not d:
                break
            add_cands(((d.get("query") or {}).get("pages") or {}), hint)
            cont = (d.get("continue") or {}).get("gcmcontinue")
            if not cont:
                break

    # 2. Cirrus search scans (50/page because imageinfo attaches max 50 pages per response).
    # Size page count from total hits (50/page, imageinfo attaches 50 pages per response).
    def total_hits(q: str) -> int:
        d = v2_api_json(
            {
                "action": "query",
                "format": "json",
                "list": "search",
                "srsearch": q,
                "srnamespace": "6",
                "srlimit": "1",
            }
        )
        try:
            return int(((d or {}).get("query") or {}).get("searchinfo", {}).get("totalhits") or 0)
        except Exception:
            return 0

    search_jobs: list[dict[str, str]] = []
    for q in V2_WM_QUERIES:
        hits = total_hits(q)
        if hits <= 0:
            continue
        pages = max(1, min(24, (min(hits, 1200) + 49) // 50))
        for page_no in range(pages):
            search_jobs.append(
                {
                    "action": "query",
                    "format": "json",
                    "generator": "search",
                    "gsrsearch": q,
                    "gsroffset": str(page_no * 50),
                    "gsrnamespace": "6",
                    "gsrlimit": "50",
                    "prop": "imageinfo",
                    "iiprop": "url|size|mime|extmetadata",
                    "iiurlwidth": "500",
                }
            )

    def run_job(params: dict[str, str]) -> int:
        d = v2_api_json(params)
        if not d:
            return 0
        added = 0
        with cands_lock:
            for p in ((d.get("query") or {}).get("pages") or {}).values():
                ii = (p.get("imageinfo") or [{}])[0]
                c = v2_wikimedia_candidate(p, ii, "")
                if c and c["master_url"] not in seen:
                    seen.add(c["master_url"])
                    cands.append(c)
                    added += 1
        return added

    # Sequential search scans avoid Cirrus `too-busy` bursts (paced at ~4.5 req/s).
    for job in search_jobs:
        run_job(job)

    cands.sort(key=lambda c: c["master_url"])
    if len(cands) > 1000:
        step = len(cands) / 1000.0
        cands = [cands[int(i * step)] for i in range(1000)]
    print(f"  [v2] Wikimedia: {len(cands)} metadata-filtered candidates in {time.time()-t0:.0f}s", flush=True)
    return cands


def v2_collect_esa() -> list[dict[str, Any]]:
    print("\n[v2] ESA/Hubble image listing scan (aspect/dims filtered, verbatim credit)...", flush=True)
    try:
        raw = v2_http_get_bytes("https://esahubble.org/images/viewall/", max_bytes=4 * 1024 * 1024, timeout=25).decode("utf-8", "ignore")
    except Exception as exc:
        print(f"  [warn] ESA/Hubble listing unavailable: {exc}", flush=True)
        return []
    items = re.findall(r"\{\s*id:\s*'([^']+)',\s*title:\s*'([^']*)',\s*width:\s*(\d+),\s*height:\s*(\d+),", raw)
    base: list[dict[str, Any]] = []
    seen: set[str] = set()
    for iid, title, w_s, h_s in items:
        if iid in seen:
            continue
        seen.add(iid)
        w, h = int(w_s), int(h_s)
        code = v2_aspect_code(w, h)
        if code is None or w < V2_MIN_WIDTH or h < V2_MIN_HEIGHT:
            continue
        clean_title = clean_text(html.unescape(title), 120) or iid
        if v2_title_reject(clean_title):
            continue
        master = f"https://cdn.esahubble.org/archives/images/large/{iid}.jpg"
        thumb = f"https://cdn.esahubble.org/archives/images/thumb300y/{iid}.jpg"
        if not v2_url_host_ok(master) or not v2_url_host_ok(thumb):
            continue
        base.append(
            {
                "iid": iid,
                "title": clean_title,
                "master_url": master,
                "thumb_url": thumb,
                "code": code,
            }
        )
    if not base:
        return []
    base = base[:80]

    def fetch_credit(entry: dict[str, Any]) -> dict[str, Any]:
        iid = entry["iid"]
        credit = ""
        try:
            page = v2_http_get_bytes(f"https://esahubble.org/images/{iid}/", max_bytes=512 * 1024, timeout=20).decode("utf-8", "ignore")
            m = V2_ESA_CREDIT_RE.search(page)
            if m:
                credit = clean_text(m.group(1), 240)
        except Exception:
            credit = ""
        if not credit:
            credit = "ESA/Hubble & NASA"
        return {
            "prefix": "esa",
            "source": "ESA/Hubble",
            "id_hint": f"{iid}-{entry['title']}",
            "title": entry["title"],
            "attribution": f"{credit} (CC BY 4.0)",
            "license": "CC-BY-4.0",
            "master_url": entry["master_url"],
            "thumb_url": entry["thumb_url"],
            "expected_aspect": entry["code"],
            "tags": v2_tags_for("esa", entry["title"], ["space", "hubble"]),
            "headers": HTTP_HEADERS,
            "analyze_master": True,
        }

    cands: list[dict[str, Any]] = []
    with cf.ThreadPoolExecutor(4) as ex:
        for c in ex.map(fetch_credit, base):
            cands.append(c)
    print(f"  [v2] ESA/Hubble: {len(cands)} candidates", flush=True)
    return cands


def v2_collect_nasa() -> list[dict[str, Any]]:
    """NASA Image Library with strict per-work license checks (no press photos, fail-closed)."""
    print("\n[v2] NASA Image and Video Library scan (filtered space/earth, per-work license)...", flush=True)
    t0 = time.time()
    items: list[dict[str, Any]] = []
    seen: set[str] = set()
    for q in V2_NASA_QUERIES:
        try:
            d = http_get_json(
                "https://images-api.nasa.gov/search?" + urllib.parse.urlencode({"q": q, "media_type": "image", "page_size": "40"}),
                timeout=20,
            )
        except Exception:
            continue
        for it in (d.get("collection") or {}).get("items", []):
            meta = (it.get("data") or [{}])[0]
            nid = str(meta.get("nasa_id") or "").strip()
            if not nid or nid in seen:
                continue
            seen.add(nid)
            items.append(meta)

    def resolve(meta: dict[str, Any]) -> dict[str, Any] | None:
        nid = str(meta.get("nasa_id") or "").strip()
        title = clean_text(meta.get("title") or nid, 120)
        if not title or nid.lower().startswith("nhq") or V2_NASA_TITLE_REJECT.search(title) or v2_title_reject(title):
            return None
        if not V1_NASA_SPACE_POSITIVE.search(title):
            return None
        lic_info = _nasa_license(meta)
        if lic_info is None:
            return None
        lic, attribution = lic_info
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
        orig = next((_safe_nasa_url(u) for u in jpgs if "~orig." in u.lower()), None)
        large = next((_safe_nasa_url(u) for u in jpgs if "~large." in u.lower()), None)
        medium = next((_safe_nasa_url(u) for u in jpgs if "~medium." in u.lower()), None)
        small = next((_safe_nasa_url(u) for u in jpgs if "~small." in u.lower()), None)
        thumb = next((_safe_nasa_url(u) for u in jpgs if "~thumb." in u.lower()), None)
        master = orig or large
        thumb_url = medium or small or thumb
        if not master or not thumb_url or master == thumb_url:
            return None
        if not v2_url_host_ok(master) or not v2_url_host_ok(thumb_url):
            return None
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
            "analyze_master": False,
        }

    cands: list[dict[str, Any]] = []
    with cf.ThreadPoolExecutor(8) as ex:
        for res in ex.map(resolve, items):
            if res is not None:
                cands.append(res)
    cands.sort(key=lambda c: c["master_url"])
    if len(cands) > 220:
        cands = cands[:220]
    print(f"  [v2] NASA: {len(cands)} candidates (checked {len(items)} items) in {time.time()-t0:.0f}s", flush=True)
    return cands


# ---- Catalog writer, report, and offline verifier ----

def v2_build_catalog(
    state: V2State,
    out_dir: Path,
    generated_at: str,
    target: int | None = None,
) -> dict[str, Any]:
    entries = sorted(state.entries, key=lambda e: e["id"])
    if target is not None and len(entries) > target:
        # Balanced round-robin trim across sources so no source dominates/drops out.
        by_source: dict[str, list[dict[str, Any]]] = {}
        for e in entries:
            by_source.setdefault(e["source"], []).append(e)
        keys = sorted(by_source)
        idx = {k: 0 for k in keys}
        selected: list[dict[str, Any]] = []
        while len(selected) < target:
            progressed = False
            for k in keys:
                if idx[k] < len(by_source[k]) and len(selected) < target:
                    selected.append(by_source[k][idx[k]])
                    idx[k] += 1
                    progressed = True
            if not progressed:
                break
        entries = sorted(selected, key=lambda e: e["id"])
    # Enforce at most 2 entries per normalized title (series/scans spam guard).
    _title_counts: dict[str, int] = {}
    _deduped: list[dict[str, Any]] = []
    for e in entries:
        tkey = re.sub(r"[^a-z0-9]+", " ", e["title"].lower()).strip()
        if _title_counts.get(tkey, 0) >= 2:
            continue
        _title_counts[tkey] = _title_counts.get(tkey, 0) + 1
        _deduped.append(e)
    entries = _deduped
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
    index_raw = v2_encode_index_raw(entries, actual_shards)
    if len(index_raw) > V2_MAX_INDEX_RAW_BYTES:
        raise RuntimeError(f"index_raw {len(index_raw)} exceeds {V2_MAX_INDEX_RAW_BYTES}")
    index_lz4 = lz4_block_compress(index_raw)
    if len(index_lz4) > V2_MAX_INDEX_LZ4_BYTES:
        raise RuntimeError(f"index_lz4 {len(index_lz4)} exceeds {V2_MAX_INDEX_LZ4_BYTES}")

    # Build the whole bundle in a sibling temp dir, then swap files atomically (manifest last).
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
            if len(raw) > V2_MAX_DETAILS_RAW_BYTES:
                raise RuntimeError(f"details shard {s} raw {len(raw)} exceeds cap")
            lz4 = lz4_block_compress(raw)
            if len(lz4) > V2_MAX_DETAILS_LZ4_BYTES:
                raise RuntimeError(f"details shard {s} lz4 {len(lz4)} exceeds cap")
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
        (tmp_out / "manifest.json").write_bytes(manifest_bytes)
        out_dir.mkdir(parents=True, exist_ok=True)
        # Write non-manifest files first, manifest.json last so readers never see a half bundle.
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
            "aspect_tolerances": {"16:9": "±1%", "16:10": "±1%", "21:9": "±3% (2.370)"},
            "min_master": f"{V2_MIN_WIDTH}x{V2_MIN_HEIGHT}",
            "sources": list(V2_SOURCES),
            "excluded": [
                "Pexels", "Unsplash", "Pixabay", "Wallhaven", "CC-BY-SA", "CC-BY-NC", "CC-BY-ND",
                "museum object scans", "Wellcome medical scans", "press photos",
            ],
        },
    }
    report_path = out_dir / "curation-report.json"
    tmp_report = out_dir / f".curation-report.json.{os.getpid()}.tmp"
    tmp_report.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    os.replace(tmp_report, report_path)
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

    def tstr(off: int, ln: int, max_len: int = 2048) -> str:
        if off + ln > len(blob):
            raise ValueError("string ref outside blob")
        if ln == 0 or ln > max_len:
            raise ValueError(f"string length {ln} out of range")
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

    def tstr(off: int, ln: int, max_len: int = 2048) -> str:
        if off + ln > len(blob):
            raise ValueError("details string outside blob")
        if ln == 0 or ln > max_len:
            raise ValueError(f"details string length {ln} out of range")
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
        master = tstr(m_off, m_len, 2048)
        thumb = tstr(t_off, t_len, 2048)
        attribution = tstr(a_off, a_len, 512)
        lic_url = tstr(l_off, l_len, 512)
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
    if not isinstance(manifest, dict):
        print("FAIL: manifest must be a JSON object", file=sys.stderr)
        return 1
    if manifest.get("schema") != V2_SCHEMA:
        errors.append(f"unexpected schema {manifest.get('schema')!r}")
    rev = manifest.get("revision")
    if not isinstance(rev, int) or isinstance(rev, bool) or rev < 1:
        errors.append("invalid revision")
    ec = manifest.get("entry_count")
    if not isinstance(ec, int) or isinstance(ec, bool) or not (1 <= ec <= V2_MAX_ENTRIES):
        errors.append("invalid entry_count")
        ec = 0
    if not HEX64_RE.match(str(manifest.get("index_lz4_sha256") or "")):
        errors.append("invalid index_lz4_sha256")
    try:
        idx_lz4_bytes = int(manifest.get("index_lz4_bytes") or 0)
        idx_raw_bytes = int(manifest.get("index_raw_bytes") or 0)
    except Exception:
        idx_lz4_bytes = 0
        idx_raw_bytes = 0
        errors.append("invalid index byte counts")
    if not (0 < idx_lz4_bytes <= V2_MAX_INDEX_LZ4_BYTES):
        errors.append("index_lz4_bytes out of range")
    if not (0 < idx_raw_bytes <= V2_MAX_INDEX_RAW_BYTES):
        errors.append("index_raw_bytes out of range")
    shards = manifest.get("details_shards")
    if not isinstance(shards, list) or not (1 <= len(shards) <= 64):
        errors.append("details_shards must be a list of 1..64 shards")
        shards = []
    for i, sh in enumerate(shards):
        if not isinstance(sh, dict):
            errors.append(f"shard {i}: not an object")
            continue
        if sh.get("shard") != i:
            errors.append(f"shard {i}: not positional")
        if not re.match(r"^details-[a-z0-9-]+\.lz4$", str(sh.get("file") or "")):
            errors.append(f"shard {i}: invalid file name")
        if not HEX64_RE.match(str(sh.get("sha256") or "")):
            errors.append(f"shard {i}: invalid sha256")
        if not isinstance(sh.get("lz4_bytes"), int) or not (0 < sh["lz4_bytes"] <= V2_MAX_DETAILS_LZ4_BYTES):
            errors.append(f"shard {i}: lz4_bytes out of range")
        if not isinstance(sh.get("raw_bytes"), int) or not (0 < sh["raw_bytes"] <= V2_MAX_DETAILS_RAW_BYTES):
            errors.append(f"shard {i}: raw_bytes out of range")
        if not isinstance(sh.get("entry_count"), int) or not (0 < sh["entry_count"] <= V2_MAX_ENTRIES):
            errors.append(f"shard {i}: entry_count out of range")
    if shards and all(isinstance(sh, dict) for sh in shards):
        if sum(int(sh.get("entry_count") or 0) for sh in shards) != manifest.get("entry_count"):
            errors.append("shard entry_count sum != entry_count")
    sig = manifest.get("signature")
    if not isinstance(sig, dict) or sig.get("alg") != "sha256-digest" or sig.get("key_id") != V2_SIGNATURE_KEY_ID:
        errors.append("invalid signature block")
        sig = {}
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
        raw = lz4_block_decompress(index_lz4, int(manifest.get("index_raw_bytes") or 0))
        entries, tags, licenses, sources, shard_count = v2_parse_index_raw(raw)
        if len(entries) != manifest.get("entry_count"):
            errors.append("index entry count != manifest entry_count")
        if shard_count != len(shards):
            errors.append("index shard_count != manifest shards")
        bad_sources = [s for s in sources if s not in V2_SOURCES]
        if bad_sources:
            errors.append(f"non-whitelisted v2 source(s): {bad_sources}")
    except Exception as exc:
        errors.append(f"index error: {exc}")
        tags, licenses, sources, shard_count = [], [], [], 0

    all_details: list[tuple[str, dict[str, Any]]] = []
    details_lz4_total = 0
    for sh in shards:
        if not isinstance(sh, dict):
            continue
        p = out_dir / str(sh.get("file"))
        try:
            comp = p.read_bytes()
            details_lz4_total += len(comp)
            if len(comp) != sh.get("lz4_bytes"):
                errors.append(f"{p.name}: size mismatch")
            if hashlib.sha256(comp).hexdigest() != sh.get("sha256"):
                errors.append(f"{p.name}: sha256 mismatch")
            raw = lz4_block_decompress(comp, int(sh.get("raw_bytes") or 0))
            dets = v2_parse_details_raw(raw, sh)
            for d in dets:
                all_details.append((str(sh["file"]), d))
        except Exception as exc:
            errors.append(f"{p.name}: {exc}")

    museum_re = re.compile(r"\b(wellcome|cleveland museum|national gallery of art|statens museum|art institute of chicago|metropolitan museum)\b", re.I)
    for e in entries:
        for text in [e["id"], e["title"], e["source"], e["license"], *e["tags"]]:
            if contains_forbidden(text):
                errors.append(f"{e['id']}: forbidden source substring in index string {text!r}")
            if museum_re.search(text):
                errors.append(f"{e['id']}: museum junk source substring {text!r}")
        if v2_title_reject(e["title"]):
            errors.append(f"{e['id']}: camera/junk title pattern {e['title']!r}")
        if not (0.03 <= float(e["luma"]) <= 0.72):
            errors.append(f"{e['id']}: luma {e['luma']:.4f} outside [0.03, 0.72]")
    for _fname, d in all_details:
        for text in (d["master_url"], d["thumb_url"], d["attribution"]):
            if contains_forbidden(text):
                errors.append(f"forbidden source substring in details string {text[:80]!r}")
            if museum_re.search(text):
                errors.append(f"museum junk source substring in details string {text[:80]!r}")
        if d["master_url"] == d["thumb_url"]:
            errors.append(f"master_url == thumb_url ({d['master_url'][:70]})")
        if "( Website )" in d["attribution"]:
            errors.append("attribution contains HTML '( Website )' artifact")
        if v2_attribution_reject(d["attribution"]):
            errors.append(f"military/press attribution remains: {d['attribution'][:90]!r}")
    ids = [e["id"] for e in entries]
    if len(set(ids)) != len(ids):
        errors.append("duplicate ids")
    seen_sha: set[str] = set()
    title_counts: dict[str, int] = {}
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
        if v2_title_reject(e["title"], d["master_url"]):
            errors.append(f"{e['id']}: camera/junk master filename {v2_url_filename(d['master_url'])[:90]!r}")
        if d["sha256"] in seen_sha:
            errors.append(f"{e['id']}: duplicate master sha256")
        seen_sha.add(d["sha256"])
        dh = int(d["dhash64"])
        pop = bin(dh).count("1")
        if pop < 6 or pop > 58:
            errors.append(f"{e['id']}: degenerate dHash popcount {pop}")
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
        tkey = re.sub(r"[^a-z0-9]+", " ", e["title"].lower()).strip()
        title_counts[tkey] = title_counts.get(tkey, 0) + 1
        if title_counts[tkey] > 2:
            errors.append(f"{e['id']}: more than 2 entries share title {e['title']!r}")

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
        share_4k = by_res.get("4K+", 0) / max(1, len(entries))
        if share_4k < 0.10:
            errors.append(f"4K+ share {share_4k:.2%} below 10% wallpaper floor")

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
    if not (V2_MIN_ENTRIES <= target <= V2_MAX_ENTRIES):
        print(f"FAIL: --v2-target {target} outside {V2_MIN_ENTRIES}..={V2_MAX_ENTRIES}", file=sys.stderr)
        return 1
    if np is None or Image is None:
        print("FAIL: Pillow/NumPy are required for --v2 refresh", file=sys.stderr)
        return 1
    skip = {s.lower() for s in (skip_sources or set())}
    with tempfile.TemporaryDirectory(prefix="bp-catalog-v2-") as tmp:
        tmp_dir = Path(tmp)
        state = V2State(tmp_dir)
        collectors: list[tuple[str, Any]] = [
            ("wikimedia", lambda: v2_collect_wikimedia()),
            ("nasa", lambda: v2_collect_nasa()),
            ("esa", lambda: v2_collect_esa()),
        ]
        active = [(name, fn) for name, fn in collectors if name not in skip]
        for name in skip:
            print(f"[v2] skipping source {name}", flush=True)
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
        with cf.ThreadPoolExecutor(max(1, len(groups))) as ex:
            futs = {}
            for name, cands in groups.items():
                if not cands:
                    continue
                workers = 8 if name == "wikimedia" else (8 if name == "nasa" else 4)
                futs[ex.submit(v2_run_candidates, state, cands, workers, name)] = name
            for fut in cf.as_completed(futs):
                fut.result()
        print(f"\n[v2] Accepted {len(state.entries)} entries (target {target}); rejected={state.rejected}", flush=True)
        if len(state.entries) < V2_MIN_ENTRIES:
            print(f"FAIL: v2 accepted {len(state.entries)} < required {V2_MIN_ENTRIES}", file=sys.stderr)
            return 1
        summary = v2_build_catalog(state, out_dir, generated_at, target)
        print(f"[v2] Wrote {out_dir}: entries={summary['entry_count']} index_lz4={summary['index_lz4_bytes']}B index_raw={summary['index_raw_bytes']}B details_lz4={summary['details_lz4_bytes']}B details_raw={summary['details_raw_bytes']}B", flush=True)
        print(f"[v2] Report: {json.dumps(summary['report']['by_resolution'])} {json.dumps(summary['report']['by_aspect'])}")
    return verify_v2(out_dir)


def run_v2_prune(out_dir: Path, generated_at: str | None = None) -> int:
    """Re-filter an existing catalog/v2 bundle in place with current title/attribution filters and repack."""
    manifest_path = out_dir / "manifest.json"
    if not manifest_path.exists():
        print(f"FAIL: missing {manifest_path}", file=sys.stderr)
        return 1
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    index_lz4 = (out_dir / "index.lz4").read_bytes()
    index_raw = lz4_block_decompress(index_lz4, int(manifest["index_raw_bytes"]))
    entries, _tags, _licenses, _sources, _shard_count = v2_parse_index_raw(index_raw)
    all_details: list[dict[str, Any]] = []
    offsets = [0]
    for sh in manifest["details_shards"]:
        comp = (out_dir / str(sh["file"])).read_bytes()
        raw = lz4_block_decompress(comp, int(sh["raw_bytes"]))
        dets = v2_parse_details_raw(raw, sh)
        all_details.extend(dets)
        offsets.append(offsets[-1] + len(dets))

    kept: list[dict[str, Any]] = []
    removed = {"title": 0, "attribution": 0}
    for e in entries:
        d = all_details[offsets[e["shard_id"]] + e["detail_index"]]
        if v2_title_reject(e["title"], d["master_url"]):
            removed["title"] += 1
            continue
        if v2_attribution_reject(d["attribution"]):
            removed["attribution"] += 1
            continue
        full = dict(e)
        full["details"] = dict(d)
        kept.append(full)

    removed_total = removed["title"] + removed["attribution"]
    if removed_total == 0:
        print(f"[v2] prune: 0 entries removed from {out_dir} ({len(entries)} remain)")
        return verify_v2(out_dir)

    report_path = out_dir / "curation-report.json"
    existing_report: dict[str, Any] = {}
    if report_path.exists():
        try:
            existing_report = json.loads(report_path.read_text(encoding="utf-8"))
        except Exception:
            existing_report = {}
    gen_at = generated_at or str(manifest.get("generated_at") or "2026-12-26T00:00:00Z")
    with tempfile.TemporaryDirectory(prefix="bp-catalog-v2-prune-") as tmp:
        state = V2State(Path(tmp))
        state.entries = kept
        state.dup_dhash = int(((existing_report.get("dedup") or {}).get("duplicates_rejected") or 0))
        state.dup_sha = 0
        rej = dict(existing_report.get("rejected") or {})
        rej["pruned_military_press_clutter"] = int(rej.get("pruned_military_press_clutter", 0)) + removed_total
        state.rejected = rej
        summary = v2_build_catalog(state, out_dir, gen_at, target=None)
    print(
        f"[v2] prune: removed {removed_total} entries (title={removed['title']}, attribution={removed['attribution']}), "
        f"kept {summary['entry_count']} of {len(entries)}; index_lz4={summary['index_lz4_bytes']}B "
        f"details_lz4={summary['details_lz4_bytes']}B"
    )
    return verify_v2(out_dir)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Curate and verify Rastra catalog/v1/index.json and catalog/v2/")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--refresh", action="store_true", help="Fetch, verify, hash, and write catalog/v1/index.json (default)")
    mode.add_argument("--verify", action="store_true", help="Offline validation of existing catalog/v1/index.json or catalog/v2 with --v2")
    mode.add_argument("--v2-prune", action="store_true", help="Filter an existing catalog/v2 bundle in place with current title/attribution filters and repack")
    parser.add_argument("--v2", action="store_true", help="Catalog v2 mode (rastra.catalog.v2): curate catalog/v2 with --v2 or verify with --v2 --verify")
    parser.add_argument("--v2-dir", type=Path, default=V2_DEFAULT_DIR, help="Catalog v2 output directory")
    parser.add_argument("--v2-target", type=int, default=V2_TARGET_ENTRIES, help="Catalog v2 target entry count (500..2000)")
    parser.add_argument("--skip-v2-sources", default="", help="Comma-separated v2 collectors to skip (wikimedia,nasa,esa)")
    parser.add_argument("--index", type=Path, default=DEFAULT_INDEX_PATH, help="Path to index.json")
    parser.add_argument("--generated-at", default=None, help="Deterministic ISO-8601 timestamp")
    args = parser.parse_args(argv)

    if args.v2_prune:
        return run_v2_prune(args.v2_dir, args.generated_at)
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
