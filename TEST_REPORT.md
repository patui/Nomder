# Nomder v0.1.0 — cloud verification

Date: 2026-12-19. Linux x86_64, Debian glibc 2.41, Rust 1.100.1. Rune commit 60cc4d6173295bc40ed772d48fe60587ee4b1669.

## Verified

- `cargo build --locked` (dev profile, debug symbols disabled): successful.
- `cargo test --locked`: 5 passed, 0 failed.
  - Markdown outline ignores fenced code; parses mixed Chinese and formatted heading text.
  - Invalid UTF-8 rejected.
  - Closing last tab restores Welcome.
  - Opening same file twice is deduplicated; changed source and outline reload.
  - Rendered text search matches styled and normal text.
- Rune's executable headless renderer produced real PNGs on the cloud CPU fallback.
  - Welcome: headings, paragraph, bullets, code colors and tables.
  - Click Math outline: actual scroll position changes and Mermaid flowchart becomes visible.
  - Theme toggle + search typing: actual dark UI, four matches and highlighted rendered text.
  - Simulated file chooser opens two files: separate tabs, Chinese/English headings and text, flowchart, TeX equation, local SVG and GFM table. Based on screenshots, all rendered.
  - During testing a local-image placeholder issue was found and corrected by retaining image handles and triggering a redraw when decoding finishes.
- Headless scripts in tests/ reproduce the interaction runs; fixture files are included.

## Not yet verified

- Actual Windows x64, Windows ARM64, macOS or Linux desktop window/display-server handling, including native picker and drag/drop on real devices. The headless file dialog was simulated.
- GPU rendering, driver compatibility, release/installer build and sizes. This cloud VM has no usable GPU adapter. CPU fallback is not a representative GPU benchmark.
- Long-file performance, screen-reader testing, exhaustive Markdown dialect coverage and all image types. The local SVG fixture works; image loading is intentionally limited to the document directory/subdirectories without automatic network fetching.
- Clipboard behavior and user-facing update/install packaging on each OS.

Next acceptance target: native Windows ARM64 on Surface, with real Chinese technical documents and display scaling.
