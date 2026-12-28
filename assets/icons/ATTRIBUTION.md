# Icon Attribution

All 61 SVG icons in this directory are Phosphor-style UI icons sourced from
[`storytold/craft-libs`](https://github.com/storytold/craft-libs)
(`crates/ui-contract/icons/phosphor/` at commit
`cdc0c31a0585ae0f2d9fe5b9409499134720c44f`), dual-licensed under MIT OR Apache-2.0.

They are embedded at compile time and rasterized once per `(icon, size_px)` via
`resvg` + `tiny-skia` into cached `egui::TextureHandle` textures tinted at draw time.
