//! #301 independent macOS native-material proof. Not the product workspace.
//! The material is one whole-surface background node. Its fallback is opaque;
//! two non-overlapping tint layers sit above it. Native composition requires
//! physical macOS testing; headless output never proves actual system blur.
#![forbid(unsafe_code)]

use rune::{App, AppSpec, Color, Cx, El, SystemMaterial, Tx, col, el, row, text, tok};

#[derive(Clone, Copy, Debug)]
struct Probe {
    enabled: bool,
    sidebar: u8,
    editor: u8,
}
impl Default for Probe {
    fn default() -> Self {
        Self { enabled: false, sidebar: 70, editor: 90 }
    }
}
fn active_requested(p: Probe, mac: bool, accessibility_requires_solid: bool) -> bool {
    p.enabled && mac && !accessibility_requires_solid
}
fn tints(p: Probe, material_requested: bool) -> (f32, f32) {
    if material_requested {
        (f32::from(p.sidebar.clamp(60, 100)) / 100.,
         f32::from(p.editor.clamp(85, 100)) / 100.)
    } else { (1., 1.) }
}

fn set_material(p: &mut Probe, tx: &mut Tx) {
    p.enabled = !p.enabled;
    // Non-mac environments exercise the opaque policy only.
    if cfg!(target_os = "macos") {
        tx.set_window_transparent(p.enabled);
    }
}

fn view(p: &Probe, cx: &mut Cx<Probe>) -> El {
    let theme = tok::theme(cx.system_dark());
    let disabled = cx.system_reduced_transparency()
        || cx.system_increased_contrast() || cx.system_contrast().is_some();
    let requested = active_requested(*p, cfg!(target_os = "macos"), disabled);
    let (sidebar, editor) = tints(*p, requested);
    let mut base = el().key("material-base").absolute(0., 0.)
        .w_full().h_full().fill(theme.bg);
    if requested {
        // AppKit's native material replaces this fill while active. If
        // unavailable, theme.bg remains opaque behind the independent tints.
        base = base.system_material(SystemMaterial::Sidebar);
    }
    let body = col().key("foreground").w_full().h_full()
        .child(row().w_full().padding(12.).fill(theme.bg.alpha(sidebar)).motion(rune::Spring::NONE)
            .child(row().key("material-toggle").role("button").focusable(true)
                .press_on_return().padding(8.).radius(4.).hover(theme.hover)
                .on_press(set_material)
                .child(text(if p.enabled { "Solid" } else { "System material" }).color(theme.text))))
        .child(row().w_full().grow(1.).min_h(0.)
            .child(col().key("sidebar-tint").w(220.).h_full().padding(16.)
                .fill(theme.bg.alpha(sidebar)).motion(rune::Spring::NONE).child(text("Files").color(theme.text)))
            .child(col().key("editor-tint").grow(1.).h_full().padding(32.)
                .fill(theme.bg.alpha(editor)).motion(rune::Spring::NONE).gap(16.)
                .child(text("Architecture overview").font(tok::type_::TITLE).color(theme.text))
                .child(text("Document text remains opaque.").color(theme.text))))
        .child(row().w_full().padding(12.).fill(theme.bg.alpha(sidebar)).motion(rune::Spring::NONE)
            .child(text(if requested {
                "Native material requested; visual activation must be observed."
            } else {
                "Solid fallback"
            }).key("material-status").color(theme.text)));
    el().key("glass-probe").w_full().h_full().fill(Color::TRANSPARENT)
        .child(base).child(body)
}

fn main() {
    App::new(AppSpec::new("Nomder Glass Probe", (930., 550.), Probe::default, view)).run();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accessibility_or_non_macos_never_requests_native_material() {
        let p = Probe { enabled: true, ..Probe::default() };
        assert!(!active_requested(p, false, false));
        assert!(!active_requested(p, true, true));
        assert!(active_requested(p, true, false));
        assert!(!active_requested(Probe::default(), true, false));
        assert_eq!(tints(p, false), (1., 1.));
    }
    #[cfg(not(target_os="macos"))]
    #[test]
    fn non_macos_view_stays_opaque_even_when_toggle_requested() {
        let mut rt=rune::Runtime::new(Probe::default(),view,(930.,550.),rune::Env::new(false,1.));
        rt.frame(0.);
        let (x,y)=rt.find("material-toggle").expect("toggle control");
        rt.pointer_down(x,y); rt.pointer_up(x,y); rt.frame(0.);
        assert!(rt.state.enabled);
        for key in ["material-base","sidebar-tint","editor-tint"] {
            let nodes=rt.elements();
            let node=nodes.iter().find(|n| n.key.as_deref()==Some(key)).expect("surface");
            assert_eq!(node.fill.a,1.);
            assert_eq!(node.opacity,1.);
        }
    }
    #[test]
    fn independently_clamps_tint_alpha() {
        let p = Probe { enabled: true, sidebar: 0, editor: 255 };
        assert_eq!(tints(p, true), (0.60, 1.));
        let p = Probe { enabled: true, ..Probe::default() };
        assert_eq!(tints(p, true), (0.70, 0.90));
    }
}
