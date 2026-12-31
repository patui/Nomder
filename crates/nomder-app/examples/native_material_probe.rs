//! #301 isolated, non-production proof for Rune's whole-window backdrop path.
//! No document access, settings writes or product startup changes.
//! Linux headless/X11/software GPU verify solid fallback only; Windows/macOS
//! physical compositor acceptance is separate.
#![forbid(unsafe_code)]

use rune::{App, AppSpec, Color, Cx, El, RendererKind, Tx, WindowBackdrop, col, row, text, tok};

#[derive(Clone, Copy, Debug)]
struct Probe {
    requested: WindowBackdrop,
    sidebar: u8,
    editor: u8,
}
impl Default for Probe {
    fn default() -> Self {
        Self { requested: WindowBackdrop::None, sidebar: 70, editor: 90 }
    }
}

fn alpha_pair(p: Probe, observed: WindowBackdrop, gpu: bool, policy_disabled: bool, focused: bool) -> (f32, f32) {
    // DWM can report accepted but draw a flat fallback for unfocused windows.
    let needs_focus = matches!(observed, WindowBackdrop::Mica | WindowBackdrop::MicaAlt | WindowBackdrop::Acrylic);
    let effective = p.requested.is_active()
        && p.requested == observed
        && gpu && !policy_disabled && (!needs_focus || focused);
    if effective {
        (f32::from(p.sidebar.clamp(60, 100)) / 100., f32::from(p.editor.clamp(85, 100)) / 100.)
    } else {
        (1., 1.)
    }
}

fn request(p: &mut Probe, tx: &mut Tx, b: WindowBackdrop) {
    if p.requested == b { return; }
    p.requested = b;
    tx.set_window_backdrop(b);
    if b == WindowBackdrop::None {
        // Clearing the requested backdrop does not return the native window
        // to opaque: restore the normal ResizeSync-eligible surface explicitly.
        tx.set_window_transparent(false);
    }
}

fn choices() -> [(WindowBackdrop, &'static str); 5] {
    [(WindowBackdrop::None, "Solid"),
     (WindowBackdrop::Mica, "Mica"),
     (WindowBackdrop::MicaAlt, "Mica Alt"),
     (WindowBackdrop::Acrylic, "Acrylic"),
     (WindowBackdrop::Blur, "Wayland Blur")]
}

fn view(p: &Probe, cx: &mut Cx<Probe>) -> El {
    let t = tok::theme(cx.system_dark());
    let observed = cx.window_backdrop();
    let disabled = cx.system_reduced_transparency() || cx.system_increased_contrast() || cx.system_contrast().is_some();
    let (sidebar, editor) = alpha_pair(*p, observed, cx.renderer_kind() == RendererKind::Gpu, disabled, cx.window_focused());
    // Separate, non-overlapping background owners. Avoid stacked alpha,
    // and never apply group opacity to children or text.
    let mut bar = row().key("material-controls").w_full().gap(8.).padding(12.).items_center().fill(t.bg.alpha(sidebar)).motion(rune::Spring::NONE);
    for (b, name) in choices() {
        // The current surface may be opaque, so capability can be false until
        // the host switches to a transparent surface. Allow requests in this
        // probe; the observed state is authoritative.
        bar = bar.child(row().key(format!("material-{name}")).h(32.).px(10.)
            .role("button").label(name).focusable(true).press_on_return()
            .radius(4.).items_center().hover(t.hover)
            .on_press(move |p: &mut Probe, tx: &mut Tx| request(p, tx, b))
            .child(text(name).font(tok::type_::LABEL).color(t.text)));
    }
    let status = format!("Requested {:?} | Observed {:?} | Sidebar {:.0}% / Editor {:.0}%", p.requested, observed, sidebar*100., editor*100.);
    col().key("probe-root").w_full().h_full().fill(Color::TRANSPARENT)
        .child(bar)
        .child(row().grow(1.).w_full().min_h(0.)
            .child(col().key("sidebar-surface").w(220.).h_full().padding(16.).gap(12.).fill(t.bg.alpha(sidebar)).motion(rune::Spring::NONE)
                .child(text("Files").font(tok::type_::TITLE).color(t.text))
                .child(text("Architecture.md").color(t.text))
                .child(text("Release notes.md").color(t.text)))
            .child(col().key("editor-surface").grow(1.).h_full().padding(32.).gap(16.).fill(t.bg.alpha(editor)).motion(rune::Spring::NONE)
                .child(text("Architecture overview").font(tok::type_::TITLE).color(t.text))
                .child(text("Text stays opaque.").color(t.text))
                .child(text("No document, storage, or product state is connected to this probe.").color(t.text))))
        .child(row().w_full().padding(12.).fill(t.bg.alpha(sidebar)).motion(rune::Spring::NONE).child(text(status).key("material-status").color(t.text)))
}

fn main() {
    App::new(AppSpec::new("Nomder Material Probe", (930., 550.), Probe::default, view)).run();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_and_unaccepted_requests_stay_opaque() {
        for b in [WindowBackdrop::None, WindowBackdrop::Mica, WindowBackdrop::MicaAlt, WindowBackdrop::Acrylic, WindowBackdrop::Blur] {
            let p = Probe { requested: b, ..Probe::default() };
            assert_eq!(alpha_pair(p, WindowBackdrop::None, true, false, true), (1., 1.));
            assert_eq!(alpha_pair(p, b, false, false, true), (1., 1.));
            assert_eq!(alpha_pair(p, b, true, true, true), (1., 1.));
        }
    }
    fn assert_surfaces(rt: &rune::Runtime<Probe>, sidebar: f32, editor: f32) {
        let elements=rt.elements();
        for (key, expected) in [("sidebar-surface",sidebar),("editor-surface",editor)] {
            let node=elements.iter().find(|n| n.key.as_deref()==Some(key)).expect("surface");
            assert!((node.fill.a-expected).abs()<0.001, "{key} fill alpha {} expected {expected}; status {:?}; focused={}",node.fill.a,elements.iter().find(|n|n.key.as_deref()==Some("material-status")).and_then(|n|n.text.as_deref()),rt.window_focused());
            assert_eq!(node.opacity,1.);
        }
        let body=elements.iter().find(|e| e.text.as_deref()==Some("Text stays opaque.")).expect("document glyphs");
        assert_eq!(body.opacity,1.);
        assert_eq!(body.text_color.expect("foreground").a,1.);
    }

    #[test]
    fn headless_actual_view_refuses_unaccepted_and_policy_blocked_alpha() {
        // Synthetic runtime observations are NOT native DWM or Wayland evidence.
        let mut rt=rune::Runtime::new(Probe::default(),view,(930.,550.),rune::Env::new(false,1.));
        rt.window_focus(true); rt.frame(0.);
        assert_surfaces(&rt,1.,1.);
        let (x,y)=rt.find("material-Acrylic").expect("Acrylic control");
        rt.pointer_down(x,y); rt.pointer_up(x,y); rt.frame(0.);
        assert_eq!(rt.state.requested,WindowBackdrop::Acrylic);
        assert_surfaces(&rt,1.,1.);
        rt.set_transparent(true);
        rt.set_window_backdrop(WindowBackdrop::Acrylic);
        rt.frame(1./60.);
        assert_surfaces(&rt,0.70,0.90);
        rt.window_focus(false); rt.frame(1./60.);
        assert_surfaces(&rt,1.,1.);
        rt.window_focus(true); rt.frame(1./60.);
        assert_surfaces(&rt,0.70,0.90);
        rt.set_system_reduced_transparency(true); rt.frame(1./60.);
        assert_surfaces(&rt,1.,1.);
        rt.set_system_reduced_transparency(false); rt.frame(1./60.);
        assert_surfaces(&rt,0.70,0.90);
        rt.set_renderer_kind(RendererKind::Cpu); rt.frame(1./60.);
        assert_surfaces(&rt,1.,1.);
    }
    #[test]
    fn matching_live_backdrop_uses_independent_tints() {
        let p = Probe { requested: WindowBackdrop::Acrylic, ..Probe::default() };
        assert_eq!(alpha_pair(p, WindowBackdrop::Acrylic, true, false, true), (0.70, 0.90));
        assert_eq!(alpha_pair(p, WindowBackdrop::Mica, true, false, true), (1., 1.));
        assert_eq!(alpha_pair(p, WindowBackdrop::Acrylic, true, false, false), (1., 1.));
        let p = Probe { requested: WindowBackdrop::Blur, sidebar: 0, editor: 255 };
        assert_eq!(alpha_pair(p, WindowBackdrop::Blur, true, false, false), (0.60, 1.));
    }
}
