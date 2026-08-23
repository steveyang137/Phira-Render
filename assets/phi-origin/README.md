# Phigros Origin monochrome note masks

These 1-bit PBM masks are derived from the `Phigros Origin` Phira resource
pack supplied for this project.

- Resource pack name: `Phigros Origin`
- Resource pack author metadata: `芋祷 | Pigeon Games`
- Converted assets: click, drag, flick, hold, and their simultaneous-note
  (`_mh`) variants
- Conversion: transparent pixels composited onto black, then source luminance
  thresholded at 50%; `1` means a lit pixel
- Hold atlas: `[50, 50]`; simultaneous Hold atlas: `[99, 99]`

Colors and hit effects are intentionally omitted because the renderer only
produces deterministic black-and-white chart geometry.
