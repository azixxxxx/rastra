# Community Video Submissions

Rastra accepts permissive open-licensed looping videos (`cc0-1.0` and `cc-by-4.0`) for inclusion in the signed community catalog. Restrictive licenses (`CC-BY-NC`, `CC-BY-SA`, `CC-BY-ND`, proprietary assets, or unverified third-party reposts) are rejected.

Local personal imports (`rastra import-video`) are intentionally separate from public submissions (`rastra submit-video`): local imports stay on disk in user config, while submissions only emit public fields.

## 1. Prepare a submission locally

Run `rastra submit-video` on a local `.mp4`, `.mov`, `.m4v`, `.webm`, or `.mkv` file (1 KiB to 256 MiB; MP4/MOV/M4V containers with `mvhd` metadata must not exceed 60 seconds):

```sh
rastra submit-video ./loop.mp4 \
  --title "Coastal Mist" \
  --license cc-by-4.0 \
  --author "Studio One" \
  --tags "coastal, mist, loop" \
  --out-dir ./submission \
  --json
```

What `crates/bp-core/src/video_submission.rs` enforces before writing `submission.json`:

- License is strictly `cc0-1.0` or `cc-by-4.0`; `cc-by-4.0` requires `--author`.
- Title, author, and tags (at most 12 tags) reject paths, email-like addresses, control characters, and tokens matching local `USER`, `USERNAME`, `LOGNAME`, `HOSTNAME`, or `COMPUTERNAME` environment variables.
- Container magic bytes match the file extension, MP4 box parsing stays bounded without scanning `mdat`, and streaming `SHA-256` verifies the file did not change during inspection.
- Neither `submission.json` nor the returned `issue_url` includes the source path, filename, username, or hostname.

## 2. Open the GitHub Issue

Open the `issue_url` emitted by `rastra submit-video`, which targets `.github/ISSUE_TEMPLATE/video-submission.yml` and prefills:

- `video-title`
- `license` (`cc0-1.0` or `cc-by-4.0`)
- `author`
- `tags`
- `sha256`

Fill in the remaining required fields before submitting:

- Direct HTTPS URL to the hosted video asset (`video-url`)
- Resolution, duration, FPS, and container (`specs`)
- All three rights and privacy attestation checkboxes (`rights-attestation`)

## 3. Maintainer review and metadata stripping

Before adding an approved video to the catalog, maintainers:

1. Verify source provenance, license text (`cc0-1.0` or `cc-by-4.0`), and absence of watermarks, private subjects, or copyrighted audio/video.
2. Confirm the downloaded asset matches the submitted `sha256`, stays within 256 MiB and 60 seconds, and decodes cleanly on macOS 15+ (AVFoundation) and Windows 11 (MediaEngine).
3. Strip container metadata, EXIF/QuickTime tags, and GPS coordinates without re-encoding:

   ```sh
   ffmpeg -i in.mp4 -map_metadata -1 -c copy out.mp4
   ```

4. Recompute the `SHA-256` digest of `out.mp4` after stripping metadata and publish that digest in the catalog entry. (If metadata bytes were removed, the final published digest differs from the pre-strip submission digest.)

## 4. Signed community catalog manifest

Catalog v1 (`crates/bp-catalog/src/index.rs`) and v2 (`crates/bp-catalog/src/index_v2.rs`) manifests carry a `signature` block supporting `sha256-digest` (integrity digest) or `ed25519` (asymmetric signature).

- Production `ed25519` manifests are verified via the `SignatureVerifier` trait in `crates/bp-catalog/src/index.rs`; unsigned or unverified `ed25519` manifests are rejected with `CatalogError::Signature`.
- Publish updated catalog manifests with `bp-catalog verify` checks passing on both `catalog/v1/index.json` and `catalog/v2/manifest.json`.
- Store only public fields (`title`, `license`, `author`, `tags`, URL, final `sha256`, and basic dimensions/duration). Never commit local uploader paths or private correspondence.

## 5. DMCA and takedown removal

To request removal for copyright, licensing, or privacy reasons, open an issue (or contact the repository maintainer via GitHub) identifying the catalog entry ID or URL and the basis for removal. Maintainers will:

1. Remove the entry from the active catalog manifest and any hosted mirror assets.
2. Re-sign and publish an incremented catalog revision so clients drop the removed entry on refresh.
3. Scrub any offending attachments from repository issues where applicable and document only the public removal record (entry ID, date, reason category) without retaining personal data.
