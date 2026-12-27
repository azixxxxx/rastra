#!/usr/bin/env python3
"""Update and validate Rastra Homebrew, Scoop, and WinGet package manifests.

Usage examples:
  # Verify manifest self-consistency, URLs, syntax, and semver >= 2.2.0:
  python3 scripts/update-manifests.py --check

  # Verify and also reject all-zero placeholder SHA-256 hashes (release gate):
  python3 scripts/update-manifests.py --check --require-real-sha256

  # Update all manifests from a release SHA256SUMS.txt file:
  python3 scripts/update-manifests.py --version 2.2.1 --checksums dist/release/SHA256SUMS.txt

  # Compute real SHA-256 hashes directly from release artifacts:
  python3 scripts/update-manifests.py --version 2.2.1 \
      --dmg dist/release/Rastra-2.2.1-macos-arm64.dmg \
      --win-zip dist/release/rastra-2.2.1-windows-x64.zip
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

SEMVER_RE = re.compile(r"^([0-9]+)\.([0-9]+)\.([0-9]+)(?:[.-][0-9A-Za-z.+-]+)?$")
HEX64_RE = re.compile(r"^[0-9a-fA-F]{64}$")
PLACEHOLDER_SHA256 = "0" * 64
REPO_BASE = "https://github.com/azixxxxx/rastra"


def validate_version(version: str) -> tuple[int, int, int]:
    if ".." in version:
        raise ValueError(f"invalid release version (contains '..'): {version!r}")
    match = SEMVER_RE.match(version)
    if not match:
        raise ValueError(f"release version must follow semver: {version!r}")
    return int(match.group(1)), int(match.group(2)), int(match.group(3))


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as fh:
        for chunk in iter(lambda: fh.read(65536), b""):
            h.update(chunk)
    return h.hexdigest().lower()


def parse_checksums_file(path: Path) -> dict[str, str]:
    out: dict[str, str] = {}
    for lineno, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split(None, 1)
        if len(parts) != 2:
            raise ValueError(f"{path}:{lineno}: malformed checksum line: {raw!r}")
        digest, name = parts[0].strip(), parts[1].strip()
        if name.startswith("*"):
            name = name[1:]
        if not HEX64_RE.match(digest):
            raise ValueError(f"{path}:{lineno}: invalid sha256 digest {digest!r}")
        out[Path(name).name] = digest.lower()
    return out


def manifest_paths(root: Path) -> dict[str, Path]:
    return {
        "homebrew": root / "packaging" / "homebrew" / "rastra.rb",
        "scoop": root / "packaging" / "scoop" / "rastra.json",
        "winget_version": root / "packaging" / "winget" / "azixxxxx.Rastra.yaml",
        "winget_installer": root / "packaging" / "winget" / "azixxxxx.Rastra.installer.yaml",
        "winget_locale": root / "packaging" / "winget" / "azixxxxx.Rastra.locale.en-US.yaml",
    }


def extract_single(pattern: str, text: str, label: str) -> str:
    m = re.search(pattern, text, re.MULTILINE)
    if not m:
        raise ValueError(f"missing {label}")
    return m.group(1)


def replace_single(pattern: str, repl: str, text: str, label: str) -> str:
    new_text, count = re.subn(pattern, repl, text, count=1, flags=re.MULTILINE)
    if count != 1:
        raise ValueError(f"failed to update {label} (expected 1 match, got {count})")
    return new_text


def check_manifests(root: Path, require_real_sha256: bool) -> int:
    paths = manifest_paths(root)
    errors: list[str] = []
    versions: dict[str, str] = {}

    for key, path in paths.items():
        if not path.is_file():
            errors.append(f"missing manifest: {path}")
    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1

    # 1. Homebrew Cask
    hb_text = paths["homebrew"].read_text(encoding="utf-8")
    try:
        hb_ver = extract_single(r'^\s*version\s+"([^"]+)"', hb_text, "homebrew version")
        hb_sha = extract_single(r'^\s*sha256\s+"([^"]+)"', hb_text, "homebrew sha256")
        hb_url = extract_single(r'^\s*url\s+"([^"]+)"', hb_text, "homebrew url")
        versions["homebrew"] = hb_ver
        expected_hb_url = (
            f"{REPO_BASE}/releases/download/v#{{version}}/Rastra-#{{version}}-macos-arm64.dmg"
        )
        if hb_url != expected_hb_url:
            errors.append(f"homebrew url mismatch: got {hb_url!r}, expected {expected_hb_url!r}")
        if not HEX64_RE.match(hb_sha):
            errors.append(f"homebrew sha256 is not 64 hex chars: {hb_sha!r}")
        elif require_real_sha256 and hb_sha.lower() == PLACEHOLDER_SHA256:
            errors.append("homebrew sha256 is still an all-zero placeholder")
    except ValueError as exc:
        errors.append(f"homebrew: {exc}")

    # 2. Scoop JSON
    try:
        scoop = json.loads(paths["scoop"].read_text(encoding="utf-8"))
        sc_ver = scoop["version"]
        sc_arch = scoop["architecture"]["64bit"]
        sc_url = sc_arch["url"]
        sc_hash = sc_arch["hash"]
        versions["scoop"] = sc_ver
        expected_win_url = (
            f"{REPO_BASE}/releases/download/v{sc_ver}/rastra-{sc_ver}-windows-x64.zip"
        )
        if sc_url != expected_win_url:
            errors.append(f"scoop url mismatch: got {sc_url!r}, expected {expected_win_url!r}")
        if not isinstance(sc_hash, str) or not HEX64_RE.match(sc_hash):
            errors.append(f"scoop hash is not 64 hex chars: {sc_hash!r}")
        elif require_real_sha256 and sc_hash.lower() == PLACEHOLDER_SHA256:
            errors.append("scoop hash is still an all-zero placeholder")
    except (json.JSONDecodeError, KeyError, TypeError) as exc:
        errors.append(f"scoop: invalid JSON schema ({exc})")

    # 3. WinGet manifests
    for key in ("winget_version", "winget_installer", "winget_locale"):
        text = paths[key].read_text(encoding="utf-8")
        try:
            ver = extract_single(r"^PackageVersion:\s*(\S+)\s*$", text, f"{key} PackageVersion")
            versions[key] = ver
            if key == "winget_installer":
                url = extract_single(r"^\s*InstallerUrl:\s*(\S+)\s*$", text, "winget InstallerUrl")
                sha = extract_single(
                    r"^\s*InstallerSha256:\s*(\S+)\s*$", text, "winget InstallerSha256"
                )
                expected_win_url = (
                    f"{REPO_BASE}/releases/download/v{ver}/rastra-{ver}-windows-x64.zip"
                )
                if url != expected_win_url:
                    errors.append(
                        f"winget InstallerUrl mismatch: got {url!r}, expected {expected_win_url!r}"
                    )
                if not HEX64_RE.match(sha):
                    errors.append(f"winget InstallerSha256 is not 64 hex chars: {sha!r}")
                elif require_real_sha256 and sha.lower() == PLACEHOLDER_SHA256:
                    errors.append("winget InstallerSha256 is still an all-zero placeholder")
            elif key == "winget_locale":
                notes_url = extract_single(
                    r"^ReleaseNotesUrl:\s*(\S+)\s*$", text, "winget ReleaseNotesUrl"
                )
                expected_notes = f"{REPO_BASE}/releases/tag/v{ver}"
                if notes_url != expected_notes:
                    errors.append(
                        f"winget ReleaseNotesUrl mismatch: got {notes_url!r}, expected {expected_notes!r}"
                    )
        except ValueError as exc:
            errors.append(f"{key}: {exc}")

    # Cross-manifest version consistency & semver >= 2.2.0
    unique_versions = set(versions.values())
    if len(unique_versions) != 1:
        errors.append(f"manifest versions disagree: {versions}")
    elif unique_versions:
        ver = next(iter(unique_versions))
        try:
            parsed = validate_version(ver)
            if parsed < (2, 2, 0):
                errors.append(f"manifest version {ver} is older than minimum 2.2.0")
        except ValueError as exc:
            errors.append(str(exc))

    if errors:
        for err in errors:
            print(f"ERROR: {err}", file=sys.stderr)
        return 1

    print(
        f"Packaging manifests OK: version={next(iter(unique_versions))} "
        f"({len(paths)} files verified, require_real_sha256={require_real_sha256})"
    )
    return 0


def update_manifests(
    root: Path,
    version: str,
    macos_sha256: str,
    win_sha256: str,
    dry_run: bool,
) -> int:
    validate_version(version)
    for label, digest in (("macOS DMG", macos_sha256), ("Windows ZIP", win_sha256)):
        if not HEX64_RE.match(digest):
            raise ValueError(f"invalid {label} SHA-256: {digest!r}")

    macos_hex = macos_sha256.lower()
    win_hex_lower = win_sha256.lower()
    win_hex_upper = win_sha256.upper()
    win_url = f"{REPO_BASE}/releases/download/v{version}/rastra-{version}-windows-x64.zip"
    notes_url = f"{REPO_BASE}/releases/tag/v{version}"
    paths = manifest_paths(root)

    # 1. Homebrew Cask
    hb_text = paths["homebrew"].read_text(encoding="utf-8")
    hb_text = replace_single(
        r'^(\s*version\s+)"[^"]+"', rf'\1"{version}"', hb_text, "homebrew version"
    )
    hb_text = replace_single(
        r'^(\s*sha256\s+)"[^"]+"', rf'\1"{macos_hex}"', hb_text, "homebrew sha256"
    )

    # 2. Scoop JSON
    scoop = json.loads(paths["scoop"].read_text(encoding="utf-8"))
    scoop["version"] = version
    scoop["architecture"]["64bit"]["url"] = win_url
    scoop["architecture"]["64bit"]["hash"] = win_hex_lower
    scoop_text = json.dumps(scoop, indent=4) + "\n"

    # 3. WinGet version manifest
    wg_ver_text = replace_single(
        r"^(PackageVersion:\s*)\S+",
        rf"\g<1>{version}",
        paths["winget_version"].read_text(encoding="utf-8"),
        "winget version",
    )

    # 4. WinGet installer manifest
    wg_inst_text = paths["winget_installer"].read_text(encoding="utf-8")
    wg_inst_text = replace_single(
        r"^(PackageVersion:\s*)\S+", rf"\g<1>{version}", wg_inst_text, "winget installer version"
    )
    wg_inst_text = replace_single(
        r"^(\s*InstallerUrl:\s*)\S+", rf"\g<1>{win_url}", wg_inst_text, "winget InstallerUrl"
    )
    wg_inst_text = replace_single(
        r"^(\s*InstallerSha256:\s*)\S+",
        rf"\g<1>{win_hex_upper}",
        wg_inst_text,
        "winget InstallerSha256",
    )

    # 5. WinGet locale manifest
    wg_loc_text = paths["winget_locale"].read_text(encoding="utf-8")
    wg_loc_text = replace_single(
        r"^(PackageVersion:\s*)\S+", rf"\g<1>{version}", wg_loc_text, "winget locale version"
    )
    wg_loc_text = replace_single(
        r"^(ReleaseNotesUrl:\s*)\S+",
        rf"\g<1>{notes_url}",
        wg_loc_text,
        "winget ReleaseNotesUrl",
    )

    updates = {
        paths["homebrew"]: hb_text,
        paths["scoop"]: scoop_text,
        paths["winget_version"]: wg_ver_text,
        paths["winget_installer"]: wg_inst_text,
        paths["winget_locale"]: wg_loc_text,
    }
    if dry_run:
        print(
            f"[dry-run] Would update {len(updates)} manifests to v{version} "
            f"(dmg={macos_hex}, win_zip={win_hex_lower})"
        )
        return 0

    for path, content in updates.items():
        path.write_text(content, encoding="utf-8", newline="\n")
    print(
        f"Updated {len(updates)} manifests to v{version} "
        f"(dmg={macos_hex}, win_zip={win_hex_lower})"
    )
    return 0


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(
        description="Update and verify Rastra Homebrew, Scoop, and WinGet manifests."
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parent.parent,
        help="Repository root directory (defaults to parent of scripts/).",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Validate manifest consistency, URLs, JSON syntax, and SHA-256 format.",
    )
    parser.add_argument(
        "--require-real-sha256",
        action="store_true",
        help="With --check, fail if any manifest still uses the all-zero placeholder hash.",
    )
    parser.add_argument("--version", help="Target semver release version (without leading v).")
    parser.add_argument(
        "--checksums",
        type=Path,
        help="Path to unified SHA256SUMS.txt containing macOS DMG and Windows ZIP digests.",
    )
    parser.add_argument("--dmg", type=Path, help="Compute macOS DMG SHA-256 directly from file.")
    parser.add_argument(
        "--win-zip", type=Path, help="Compute Windows ZIP SHA-256 directly from file."
    )
    parser.add_argument("--macos-sha256", help="Explicit 64-hex SHA-256 for the macOS DMG.")
    parser.add_argument("--win-sha256", help="Explicit 64-hex SHA-256 for the Windows ZIP.")
    parser.add_argument("--dry-run", action="store_true", help="Print planned changes only.")
    args = parser.parse_args(argv)

    if args.check:
        return check_manifests(args.root, args.require_real_sha256)

    if not args.version:
        parser.error("either --check or --version is required")

    validate_version(args.version)
    dmg_name = f"Rastra-{args.version}-macos-arm64.dmg"
    win_name = f"rastra-{args.version}-windows-x64.zip"

    sums: dict[str, str] = {}
    if args.checksums:
        sums = parse_checksums_file(args.checksums)

    macos_sha = (
        args.macos_sha256
        or (sha256_file(args.dmg) if args.dmg else None)
        or sums.get(dmg_name)
        or PLACEHOLDER_SHA256
    )
    win_sha = (
        args.win_sha256
        or (sha256_file(args.win_zip) if args.win_zip else None)
        or sums.get(win_name)
        or PLACEHOLDER_SHA256
    )
    return update_manifests(args.root, args.version, macos_sha, win_sha, args.dry_run)


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
