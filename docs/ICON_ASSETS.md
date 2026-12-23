# Canonical Nomder app icon

`assets/nomder.svg` is the sole design source. The runtime icon uses the generated 256×256 PNG; Windows requires a generated ICO resource (256, 128, 64, 48, 32, 16 pixels). All sizes derive directly from the vector, not from resizing a raster. The offline generator uses Rune's sandboxed vector rasterizer and PNG encoder already present in the pinned dependency; it is not part of startup or document rendering.

```sh
cargo run --locked --release --example generate_icons -- --check
cargo run --locked --release --example generate_icons -- --out /tmp/nomder-icons
# After reviewing the generated assets:
cargo run --locked --release --example generate_icons -- --write
```

Do not hand-edit the PNG or ICO. Existing Windows packaging embeds the checked ICO; its PE resource verification remains separate from this asset generation.

The Linux verification generated all six ICO resources from the unchanged source SVG. The embedded 256px PNG is byte-identical to the standalone generated PNG. Smaller resources are bottom-up 32-bit BGRA DIBs with matching alpha and AND masks; the transparent edges and existing logo design were checked at all six sizes. The 256px raster differs from the previous raster only by minor rasterization/color rounding, while direct small-size rasterization avoids deriving small icons from the large PNG. Two repeat checks produced identical bytes. Native window icons still use existing PNG/ICO integration; there is no startup-time rasterization or new runtime dependency. Windows PE packaging remains a separate platform test.

Ordinary Linux Release ELF `546f58062e9793f73b639142607242332d5b91a52c8d9d9ccb9af4c47697cbc6`: wide native light/dark UI replay passed, and full workspace regression 409 passed / 0 failed / 3 existing skips.
