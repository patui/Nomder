# Native window materials (#301) — Phase A source audit

Status: **source audit, isolated probes and independent preference domain; no product UI behavior changed yet**.

- Nomder master: `f5a91ad4b482a7e01d213cd22551cca88cbaea10`.
- Rune pinned: `60cc4d6173295bc40ed772d48fe60587ee4b1669`, verified via `patches/rune.lock` and isolated `./bootstrap.sh --prepare-only`.
- Task branch `gpt/native-translucent-appearance`; owner GPT Dot. Existing settings/theme (#191/#227), startup policy (#176/#86), architecture/editor (#131/#6) contracts are maintained.

## Verified upstream API and limitations

| Capability | Pinned implementation | Implication |
|---|---|---|
| Whole-window backdrop | `crates/rune-el/src/window/backdrop.rs`: Mica/MicaAlt/Acrylic Windows 11 22H2+ hardware DirectComposition, Blur eligible Wayland | Use one native background with separate translucent foreground fills, no full-window opacity; unsupported reports None. macOS is not supported by this API. |
| Runtime transition | `crates/rune-el/src/el/tx/window.rs`: `set_window_backdrop`, `set_window_transparent` | Supported backdrop can switch an opaque window to transparent. Windows/X11 native window recreation is cloaked, but must test real focus/IME/resize/first-present. Clearing backdrop alone does not restore opaque window. Returning opaque restores ResizeSync eligibility. |
| Effective vs requested | `Cx::window_backdrop`, `Cx::window_backdrop_supported`, `Cx::window_focused`, `Cx::system_reduced_transparency`, `Cx::renderer_kind` | Never enable translucent fill by request alone. DWM accepting a variant does not prove live blur under inactive/battery/high contrast policies. A solid fallback must remain readable. |
| Per-element material | `crates/rune-el/src/el/backdrop.rs`: `SystemMaterial`, `MaterialParams` | macOS native underlays replace element fill while active; they ignore ancestor clip. Need explicit background element and independent opaque/alpha overlay, not nested glass nodes. Windows per-element effects are opt-in `windows-system-material` and may cost extra composition; avoid if a single whole-window backdrop works. Default cap 4. |
| In-window blur | `El::backdrop_blur` | Blurs existing same-window paint, not desktop. No desktop screenshot or offscreen custom capture. |
| Upstream native example | `examples/settings/src/panes.rs`, `controls.rs`, `main.rs`; `examples/glass-card/src/main.rs` | Reuse documented host transition, semantic controls and requested/actual state tests. No need to change the Rune revision merely to access these APIs. |

## Current product paint and state

- `nomder-app/src/app.rs::build` uses existing native titlebar and `startup::gpu_policy`. Windows CPU-first with staged GPU handover was required for #86/#88. Do not make default window transparent or switch GPU policy as a shortcut; only activate after a proven opt-in host transition.
- `ui/theme/mod.rs::WindowTheme` resolves one semantic snapshot per frame. Palette's `reading`, `top`, and `sidebar` currently opaque.
- `ui/mod.rs::view` has root Fill, `workspace-content` fill and additional tab fill; editor/preview/continuous/live panes add own backgrounds, as do Files/Outline and Rune Kit controls. Multiplying those alpha values would double/triple composite tint. Implement a single owner per mutually exclusive surface; keep text and semantic token values opaque. Do not change ordinary control/selection colors by applying global group opacity. Retain opaque settings/dialog/history surfaces initially until individually accepted.
- `nomder-core/src/settings_pref/mod.rs` describes persisted keys; `ui/theme/settings.rs` already owns appearance controls. Add one bounded, versioned material preference with independent revision and atomic validation/persist, retain existing `appearance-v1` typography store and `theme-v1` compatibility. Use Settings preference outcome diagnostics and avoid typography invalidations.
- Backend requested/effective state and fallback reason are separate; activation/demotion must not be logged as granted until observed. Keep solid on unsupported software GPU, remote/session restriction, high contrast or reduced transparency. Default remains pixel-equivalent Solid.

## Proposed staged implementation

1. **Proof before app change**: minimal Rune probe with opaque default, runtime material switch, independent tint of two non-overlapping panels; exercise actual composition, toggle Solid restores opacity, focus/resize state, fallback. Check `WindowBackdrop` support, status and OS focus policy; macOS uses a native backdrop node only (no fake glass on unsupported Linux). Real Linux/X11/software GPU only certifies correct fallback; headless tests simulate state but don't prove native composition.
2. **Product gate**: source-safe appearance persistence + pure effective policy (clamp percentages, prefer one backdrop, distinguish selected vs active; solid on reduced transparency/high contrast; theme-tint with readable contrast). No recurring opacity updates or document view rebuild on every material request. Route change through existing settings lifecycle. Render one background per surface; avoid per-region system effects on Windows unless necessary. Use platform material where supported; don't offer Mica on macOS/Linux or unsupported controls for native blur radius.
3. **Integration**: real UI controls and opaque fallback across Source/Live Edit/Split/Preview, Files/Outline, tabs, modal/focus; toolbar, caret/IME, selection, save/reopen and scroll unaffected. Toggle existing theme, maximize, narrow/resizing, GPU handover, failure/resume. Record exact old/candidate, frame/ACK/scroll/PSS, startup, support and fallback. No Actions and no unverified master merge; do not change any other agent's issue.

## Proof boundaries

No physical Windows ARM64/x64 or macOS measurements are available from source audit. Do not label the phase as product-ready or silently replace GPU path. The opt-in setting remains gated on successful real platform acceptance; safe Solid remains the default.

## Phase A1 / B0 checkpoint

The task branch contains two minimal Runnable Rune examples and a platform-neutral preference foundation. Neither example is a Nomder editor window and no default window behavior is changed.

- `cargo test --locked --example native_material_probe --example native_glass_probe -- --test-threads=1`: six focused probe tests passed in the final headless run. Real Rune view trees were constructed and controls clicked in Runtime. A headless injected whole-window accepted value yields independently tinted panels, glyph text and group opacity both remain 1.0; unfocus, GPU/CPU downgrade and Reduce Transparency return solid on the next simulated frame. A macOS-material request on non-macOS stays opaque. Native OS acceptance is **not** established by injected Runtime observations.
- The initial headless assertion failed (opaque surface remained after synthetic backdrop change). Retest explicitly establishes synthetic surface transparency, and surface material transitions use `Spring::NONE` so the fallback cannot be slowly animated. The first failure is preserved in private QA records; all six tests passed on the final single-frame synthetic transition run. This does not establish native transition correctness.
- Xorg dummy display attempts failed to create listeners; a minimal isolated AF_UNIX socket returned EPERM in this execution environment. Xvfb/Wayland compositor are not installed. Escalated local test also failed. No Linux real-window screenshot, compositor, latency, or first-frame acceptance is claimed.
- `nomder_core::theme::material` defines a separate bounded `window-material-v1` store, Solid default, independent limits (sidebar 60–100%, editor 85–100%), validated atomic writes and monotonic material revision independent of typography/document state. Requested vs accepted vs macOS node request are distinct. The latter is not a statement about actual pixels. Existing theme-v1 and appearance-v1 formats are untouched. Settings command outcome uses the existing domain vocabulary.
- The conservative SDR contrast-floor calculator uses both linear and encoded-sRGB blending over black/white backdrop extremes. For standard theme primary/secondary/muted text, the nominal 70% / 90% tint may need raising: for example Neutral Light approximately 80% / 90%, Neutral Dark approximately 98% / 97%. This is an engineering bound for unknown backgrounds, **not** the actual appearance of OS-tinted Acrylic/Glass. Real native material tint/contrast measurement may permit less restrictive floors; do not arbitrarily weaken accessibility, adjust unrelated colors, or advertise 70% everywhere.
- Physical acceptance and final production integration remain open. Do not merge an incomplete feature merely because these isolated tests passed.

### Reproduce the small proof on native hosts

Use the exact branch and isolated build output. Prepare the pinned Rune checkout as documented in AGENTS.md. On Windows PowerShell set a dedicated `$env:CARGO_TARGET_DIR` then `./bootstrap.ps1 -PrepareOnly` (check script invocation on the current branch), and run:

```text
cargo run --locked --example native_material_probe
```

On macOS, `./bootstrap.sh --prepare-only` with independent CARGO_TARGET_DIR and:

```text
cargo run --locked --example native_glass_probe
```

On supported Linux Wayland use the first probe; X11, software GPU, unsupported compositor must stay Solid. The probes must not read/write real documents, apply startup policy, or change user accessibility settings. Use a synthetic fixture/wallpaper/behind-window pattern and capture requested vs observed material, both tint panes, actual foreground glyph contrast, focus, toggle on/off, resize/maximize/restore, startup and first present. Test the opaque default as a negative control; preserve screenshots and logs. Do not confuse the native material demo (which may recreate a native host) with Nomder's own #86/#176 startup/IME/viewport acceptance.
