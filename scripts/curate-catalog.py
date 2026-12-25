#!/usr/bin/env python3
"""Curate and verify Bloodpaper catalog/v1/index.json (schema bloodpaper.catalog.v1).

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
import hashlib
import html
import io
import json
import os
import re
import sys
import tempfile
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

SCHEMA = "bloodpaper.catalog.v1"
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
    "User-Agent": "BloodpaperCatalog/1.0 (+https://github.com/azixxxxx/bloodpaper)",
    "Accept": "*/*",
}
AIC_HEADERS = {
    **HTTP_HEADERS,
    "AIC-User-Agent": "BloodpaperCatalog/1.0 (+https://github.com/azixxxxx/bloodpaper)",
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
    return (int(hex_a, 16) ^ int(hex_b, 16)).bit_count()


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
    "www.artic.edu",
    "artic.edu",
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


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Curate and verify Bloodpaper catalog/v1/index.json")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--refresh", action="store_true", help="Fetch, verify, hash, and write catalog/v1/index.json (default)")
    mode.add_argument("--verify", action="store_true", help="Offline validation of existing catalog/v1/index.json")
    parser.add_argument("--index", type=Path, default=DEFAULT_INDEX_PATH, help="Path to index.json")
    parser.add_argument("--generated-at", default=DEFAULT_GENERATED_AT, help="Deterministic ISO-8601 timestamp")
    args = parser.parse_args(argv)

    if args.verify:
        return verify_index(args.index)
    return run_refresh(args.index, args.generated_at)


if __name__ == "__main__":
    raise SystemExit(main())
