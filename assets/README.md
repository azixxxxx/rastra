# Bloodpaper Icon Assets

Sharp `0px` Bauhaus architectural application icon matching the `Twilight Slate` palette in `docs/DESIGN.md`:

- Ground: `#262A30`
- Drafting frame & crosshairs: `#3E444E`
- Corner `+` registration ticks: `#8E97A4`
- Geometric stepped `B` glyph: `#EAECEF`
- Single accent square: `#D95F43`

## Files

- `icon.svg`: canonical vector master (`1024x1024`, 16x16 logical grid, unit `64`).
- `generate-icons.py`: deterministic generator (4x supersampled PIL rendering matching `icon.svg`, crisp pixel-snapped `16x16` frame).
- `icon.png`: `1024x1024` RGBA PNG.
- `icon.icns`: macOS icon bundle (`16`, `32`, `128`, `256`, `512` at `@1x`/`@2x`) built with `iconutil`.
- `icon.ico`: Windows multi-size icon (`16`, `24`, `32`, `48`, `64`, `128`, `256`).
- `icon.rc`: Windows resource script referencing `icon.ico`.

## Regeneration

```sh
office-py assets/generate-icons.py
```

On non-macOS hosts where `iconutil` is unavailable, `generate-icons.py` still updates `icon.png`, `icon.ico`, and `icon.rc` and prints a warning before skipping `icon.icns`.
