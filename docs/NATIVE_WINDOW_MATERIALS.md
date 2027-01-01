# Native window materials (#301) — source audit and gated app candidate

Status: **source audit, isolated probes, independent preference domain, and opt-in experimental app candidate; default behavior remains Solid. Native-compositor acceptance is pending.**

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

No physical Windows ARM64/x64 or macOS measurements are available from source audit. Do not label the phase as product-ready or silently replace GPU path. Safe Solid remains the default; explicitly selected material stays capability-gated and real platform acceptance remains required.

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


## Phase B — experimental application candidate

The task branch exposes the controls directly in Settings → Appearance.
No environment variable or command line flag is needed. It is not a
production release. Solid is the default; the bounded preference is
loaded independently. The ordinary Solid path avoids material host
requests, contrast work and material-specific animation changes.

- Per-window coordinator in the existing StateSlots mechanism observes
  actual host backdrop, settled hardware GPU tier, startup readiness,
  focus, high contrast, and reduced transparency. Requests are deduplicated
  and deferred until the ordinary workspace is safe (no modal, composition,
  file picker, settings/history, or rename). Inactive/unsafe fallback
  paint is immediate; there is no per-frame timer. A macOS native node
  request is reported as a request, not proven pixels.
- Windows material choices: Solid, System, Mica, Mica Alt, Acrylic.
  macOS: Solid, System, Glass (native AppKit Sidebar material family,
  not a claim of Liquid Glass); Wayland: Solid, System when supported.
  X11/other: Solid. Native host refusal retains opaque paint.
- Sidebar and editor opacity are independent, persisted in the bounded
  material-only preference store. Dragging changes a draft; completed
  changes persist, cancelled/stale route callbacks do not commit.
  Failed persistence retains the last committed preference. The editor
  includes Source, Live Edit, both Split panes, and Preview including
  GitHub-style colors. The workspace uses transparent intermediate
  containers rather than stacking tinted parent and child fills.
  Text, controls and other semantic foregrounds retain their own colors.
  Settings/history and overlapping narrow drawers stay opaque.
- Diagnostic coverage: existing typed app logger; one record per changed
  policy observation or deduplicated host request, and existing settings
  persist outcome/version. No paths, document text, IME/clipboard payload,
  or new file logging location. Real native timings and pixel acceptance
  are still outstanding.

### Native host candidate acceptance (not yet performed)

On the isolated task branch, follow the existing platform bootstrap
instructions and set a dedicated CARGO_TARGET_DIR. Then run:

On any supported OS:
```sh
cargo run --locked --bin nomder
```
Or launch your newly built executable normally. Open Settings → Appearance
→ Window material (experimental), choose Acrylic (Windows), Glass (macOS),
or the supported system material. Default Solid and disabled sliders
indicate that no translucent material is requested.

With a synthetic document and controlled contrasting desktop backdrop:
record Solid baseline, then choose the appropriate material in Settings
and set independent opacities, return to workspace and inspect effective
percentages. Check all four modes, Files/Outline, narrow drawers, resize,
maximize/restore, focus/unfocus, dark/light/System/HC, Reduce Transparency,
IME and selection, save/reopen and exact source bytes. Repeat with solid
and an unsupported or software compositor as negative controls. Test
restart/settings persistence and using existing diagnostics; record
startup/first-present, input/scroll P95 and PSS against exact stock master.
No native test is satisfied by synthetic injected Rune host observations.
Do not enable material by default or merge while these gates are pending.


## Phase B1 validation checkpoint (2027-01-01)

All changes are still gated; this is a reviewable test branch, not a release.
The original application sweep on `68c80bd` (app test binary SHA256
`ef74f6e6dc2321b5d90cd62c027aa45e7f1c4062ff54d852a785ebb80b8521be`)
completed **847 passed, 2 failed, 3 ignored**. The new state-slot count
test was corrected and independently retested (10/10). No production
Rust changes occurred after that sweep; subsequent commits change only
test fixtures / documentation. An existing asynchronous windowed Find
fixture was independently reproduced on master and tracked as [#302](https://github.com/patui/Nomder/issues/302).
The exact unchanged master fixture failed 5/5 alternating runs, as did
candidate. A diagnostic test on unchanged master production source proved
the pending F3 step delivered the target once the worker finished, and
the new material-specific test now waits for the actual result, checks
the painted target heading lies entirely in the preview viewport and
verifies exact source bytes and active match with and without injected
backdrop acceptance.

| Scope | Result | Exact tested source |
|---|---|---|
| App suite, initial production candidate | 847 pass / 2 fail / 3 ignored | `68c80bd` |
| App StateSlots | 10 pass | `0eb43ce`; test-only correction |
| Core | 363 pass / 1 existing ignored | `0eb43ce` |
| Platform + Windows-host unit tests on Linux | 2 + 6 pass | `0eb43ce` |
| Workspace check and architecture guardrails | pass; 0 errors / 32 existing warnings | `0eb43ce` |
| Material app headless tests with painted-heading check | 7 pass / 0 fail | `cadbd0d29329454e6aa733d05206e5c20f46162c`; app test binary SHA256 `3724e3da8ce9c9005a468126c4e565648f07b8ecf33fa94ad7a6a2239daf2f16` |

Full workspace test command is **not** reported as green: #302 remains
a baseline fixture failure. Source changes after `68c80bd` are strictly
in `state_slots_tests.rs`, `ui/theme/material/tests.rs` and docs.
All results are Linux x86_64 locked tests, including actual Rune headless
runtime view-tree checks with simulated host capabilities; not OS-native
composition, real-window timing or Windows-host platform acceptance.
Use the native host candidate steps above on the reviewable branch before
opening a release-quality PR. No change to default Solid or upstream pin;
no Actions, no physical-compositor claim, no merge.
