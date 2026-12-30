# Unified Semantic Native Theme System (#227)

## Architecture Overview

Nomder resolves one immutable semantic theme snapshot (`WindowTheme`) per window frame from:
1. `nomder_core::theme::ThemeState` (committed preference + optional in-memory transient preview + monotonic generation counter); and
2. Live OS accessibility signals exposed by Rune (`Cx::system_dark()`, `Cx::system_increased_contrast()`, `Cx::system_contrast()`).

At window-view entry the controller observes the host before any UI adapter reads the theme. It keeps one resolved snapshot per window. An effective appearance or contrast change replaces the snapshot and emits one `theme_system_change`; repeated frames do neither. Explicit Light/Dark and Standard/High ignore their corresponding OS changes, but the latest OS inputs remain available when returning to System. Host observation does not persist preferences or write document/session data.

UI surfaces (`rune_kit::Kit`, `rune::tok::Theme`, workspace `Palette`, History `Ink`, document scrollbars, Live Edit code blocks, and Nomder Preview style) consume semantic roles rather than theme IDs or ad-hoc color pairs.

### Ownership Boundaries
- **#227 (Theme System)**: canonical semantic token contracts, offline OKLCH generator, built-in themes, transient preview/persistence state machine, and Appearance controls.
- **Independent settings preserved**: Preview presentation style (`Nomder` / `GitHub`), Editor font, and Preview font remain independently selectable and persisted in their own stores.
- **#200 / #191 / #190**: widget geometry/overlay portals, settings shell ownership, and motion primitives remain separate.

## Built-in Themes & Deterministic OKLCH Generator

- Source & generator: `scripts/generate_themes.py` (pure Python 3 stdlib, no runtime generation or external dependencies).
- Generated Rust table: `crates/nomder-core/src/theme/generated.rs` (checked in; verify determinism with `python3 scripts/generate_themes.py --check`).
- Built-in palettes (4 themes × 4 modes = 16 variants):
  - `Neutral` (default; pins exact existing Codex-like workspace pixels in Standard Light `#FFFFFF`/`#F7F7F7`/`#E6E6E6`/`#6A7282` and Standard Dark `#1E1F22`/`#2A2B2D`/`#38393B`/`#B0B7C1`)
  - `Warm` (warm ivory / espresso)
  - `Matcha` (calm sage / forest paper)
  - `Tide` (cool slate / coastal ink)
- Each theme provides Standard Light, High-Contrast Light, Standard Dark, and High-Contrast Dark variants with automated sRGB gamut mapping and WCAG contrast enforcement:
  - Normal text, secondary/muted text, gutter, links, diff/status labels, and syntax tokens: >= 4.5:1
  - High-contrast principal text, links, selection, accent foreground, diff/status, and syntax tokens: >= 7.0:1
  - Focus ring, caret, and strong control borders: >= 3.0:1
  - Chrome `divider` (Standard variants): about 1.25:1 on the light canvas and about 1.4:1 on the dark canvas, and always subtler than `border`. Neutral Standard pins `#E6E6E6` / `#38393B`; Warm, Matcha, and Tide generate a hue-tinted divider at the same subtlety (#265). High-contrast dividers stay strong (>= 3.0:1). The app maps `divider` to the kit roles `border_muted`, `border_weak`, `border_disabled`, and `separator`, so hairlines, pane dividers, and subdued rules share this subtlety; focus rings and control outlines use `focus_ring`, `border`, or `border_strong` and are unaffected.

## Persistence & Diagnostics

- Store file: `theme-v1` in Nomder's state directory (header `nomder-theme-v1`, max 512 bytes, atomic write via `nomder_core::files::replace`, changed-only persistence).
- Unknown IDs or corrupt files fall back safely to defaults; disk write failures report truthfully in `State::status` and preserve the last saved preference.
- Structured privacy-safe `app_log` events (`target = "theme"`): `theme_preview`, `theme_cancel_preview`, `theme_apply`, `theme_reset`, `theme_system_change`, `theme_persist_failed` — logging only static IDs, flags, and generation counts (never document content, paths, or dynamic input).

## T4 Follow-up Scope

- Native Windows ARM64 / Windows x64 release visual screenshot matrix and real GPU/composited-pixel verification remain for native Windows hardware replay.
- Restrained color transition animation will integrate with #190 once the shared motion primitive policy lands.

## Reproduce and verify host synchronization

Build Nomder with the Rune inspector and run:

```sh
python3 -B tests/verify-system-theme.py /path/to/nomder /new/output/directory
```

The replay uses synthetic BOM/CRLF Markdown and isolated profiles. In the same running
window it flips the Rune host's dark/light and increased-contrast inputs under Preview
and Split, then samples actual chrome and GitHub canvas pixels. It checks profile and
document bytes, a clean recovery from a malformed theme preference, and deduplicated
privacy-safe transition events. Classic Neutral standard and non-Neutral semantic
palettes have separate RGB oracles. These injected window inputs verify the renderer,
not physical Windows/macOS delivery of OS appearance notifications.
