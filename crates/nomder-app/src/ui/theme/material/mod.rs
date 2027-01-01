//! #301 experimental, opt-in material coordinator.
//! Available directly in Appearance settings; Solid is the default.
//! The ordinary Solid path is unchanged. No compositor capability is inferred
//! from a request; whole-window activation requires Rune's actual observation.
//! No document or typography preference is modified.
mod controls;
#[cfg(test)]
mod tests;

use crate::{app_log::{self, Level, Value}, state_slots::{Slot, StateSlots}, workspace::State};
use nomder_core::{settings_pref::{self, PersistOutcome}, theme::{
    material::{contrast_safe_opacity, HostMaterialFacts, HostMaterialState,
        MaterialChoice, MaterialPlan, MaterialPlatform, MaterialPreference, MaterialStatus, MaterialStore, NativeMaterial},
    ResolvedTheme, Rgb,
}};
use rune::{Color, Cx, El, RendererKind, RenderTier, SystemMaterial, Tx, Waker, WindowBackdrop};
use std::cell::Cell;
use super::Palette;
pub(in crate::ui) use controls::display_controls;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Observation {
    revision: u64,
    preference: MaterialPreference,
    plan: MaterialPlan,
    can_request: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ContrastKey {
    theme: ResolvedTheme,
    github: bool,
    sidebar: u8,
    editor: u8,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ContrastCache {
    key: ContrastKey,
    sidebar: u8,
    editor: u8,
}

struct Coordinator {
    platform: MaterialPlatform,
    store: MaterialStore,
    draft: Option<MaterialPreference>,
    wake: Option<Waker>,
    last_request: NativeMaterial,
    latest: Cell<Option<Observation>>,
    pending: Cell<Option<Observation>>,
    contrast_cache: Cell<Option<ContrastCache>>,
}
impl Default for Coordinator {
    fn default() -> Self {
        Self {
            platform: platform(), store: MaterialStore::default(),
            draft: None, wake: None, last_request: NativeMaterial::None,
            latest: Cell::new(None), pending: Cell::new(None), contrast_cache: Cell::new(None),
        }
    }
}

static STATE: Slot<Coordinator> = Slot::new_untracked_mut();
pub(crate) fn register_slots(slots: &mut StateSlots) {
    slots.register(&STATE, Coordinator::default());
}

fn platform() -> MaterialPlatform {
    if cfg!(target_os = "windows") { MaterialPlatform::Windows }
    else if cfg!(target_os = "macos") { MaterialPlatform::MacOs }
    else if cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        // This is only a candidate. A host using X11 instead, a compositor
        // without blur support, or a software surface will refuse activation.
        MaterialPlatform::Wayland
    } else { MaterialPlatform::Other }
}

pub(crate) fn init(s: &mut State) {
    let c = s.slots.poll_mut(&STATE);
    c.platform = platform();
    c.store = MaterialStore::load_user();
    s.slots.touch(&STATE);
}

pub(crate) fn setup(s: &mut State, wake: Waker) {
    s.slots.poll_mut(&STATE).wake = Some(wake);
}

fn preference(s: &State) -> MaterialPreference {
    let c = s.slots.get(&STATE);
    c.draft.unwrap_or_else(|| c.store.current())
}

pub(crate) fn cancel_draft(s: &mut State) {
    if s.slots.poll_mut(&STATE).draft.take().is_some() { s.slots.touch(&STATE); }
}

fn save(s: &mut State, next: MaterialPreference) {
    let c = s.slots.poll_mut(&STATE);
    c.draft = None;
    let report = settings_pref::apply_window_material(&mut c.store, next);
    s.slots.touch(&STATE);
    app_log::app_log!(
        if report.result.outcome == PersistOutcome::Failed { Level::Warn } else { Level::Info },
        "settings_pref", "persist",
        "domain" => Value::Code(report.result.domain.id()),
        "outcome" => Value::Code(report.result.outcome.code()),
        "version" => Value::Count(report.result.domain_version)
    );
    if report.result.outcome == PersistOutcome::Failed {
        s.status = "Could not save background material preferences. Keeping the last saved appearance.".into();
    } else if report.result.outcome == PersistOutcome::NoStorage {
        s.status = "Background material preferences are session-only.".into();
    } else if s.status == "Could not save background material preferences. Keeping the last saved appearance."
        || s.status == "Background material preferences are session-only." { s.status.clear(); }
}

fn observed(b: WindowBackdrop) -> NativeMaterial {
    match b {
        WindowBackdrop::Mica => NativeMaterial::Mica,
        WindowBackdrop::MicaAlt => NativeMaterial::MicaAlt,
        WindowBackdrop::Acrylic => NativeMaterial::Acrylic,
        WindowBackdrop::Blur => NativeMaterial::WaylandBlur,
        _ => NativeMaterial::None,
    }
}
fn backdrop(b: NativeMaterial) -> WindowBackdrop {
    match b {
        NativeMaterial::Mica => WindowBackdrop::Mica,
        NativeMaterial::MicaAlt => WindowBackdrop::MicaAlt,
        NativeMaterial::Acrylic => WindowBackdrop::Acrylic,
        NativeMaterial::WaylandBlur => WindowBackdrop::Blur,
        _ => WindowBackdrop::None,
    }
}
fn native_code(b: NativeMaterial) -> &'static str {
    match b {
        NativeMaterial::None => "none",
        NativeMaterial::Mica => "mica",
        NativeMaterial::MicaAlt => "mica_alt",
        NativeMaterial::Acrylic => "acrylic",
        NativeMaterial::WaylandBlur => "wayland_blur",
        NativeMaterial::MacGlass => "mac_glass_node",
    }
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct Frame {
    plan: Option<MaterialPlan>,
}
impl Frame {
    fn ordinary() -> Self { Self { plan: None } }
    pub(in crate::ui) fn paints(self) -> bool {
        self.plan.is_some_and(|p| matches!(p.status,
            MaterialStatus::WholeWindowAccepted | MaterialStatus::MacNodeRequested)
            && (p.sidebar < 100 || p.editor < 100))
    }
    pub(in crate::ui) fn palette(self, mut p: Palette) -> Palette {
        if let Some(m) = self.plan.filter(|_| self.paints()) {
            p.top = p.top.alpha(f32::from(m.sidebar) / 100.);
            p.sidebar = p.sidebar.alpha(f32::from(m.sidebar) / 100.);
            p.reading = p.reading.alpha(f32::from(m.editor) / 100.);
        }
        p
    }
    pub(in crate::ui) fn root(self, base: El, opaque: Color) -> El {
        if !self.paints() { return base; }
        if self.plan.is_some_and(|p| p.status == MaterialStatus::MacNodeRequested) {
            // A single native background node. If AppKit cannot draw the
            // material, the opaque theme fill remains behind the tinted panes.
            base.fill(opaque).system_material(SystemMaterial::Sidebar)
        } else { base.fill(Color::TRANSPARENT) }
    }
}

fn rgb_of(c: Color) -> Rgb {
    let srgb = |v: f32| {
        let v = v.clamp(0.,1.);
        let x = if v <= 0.0031308 { 12.92*v } else { 1.055*v.powf(1./2.4)-0.055 };
        (255.*x).round() as u8
    };
    Rgb::new(srgb(c.r),srgb(c.g),srgb(c.b))
}

fn protect_contrast(c: &Coordinator, mut plan: MaterialPlan, theme: ResolvedTheme, github: bool) -> MaterialPlan {
    if (plan.sidebar, plan.editor) == (100,100) { return plan; }
    let key = ContrastKey { theme, github, sidebar: plan.sidebar, editor: plan.editor };
    let safe = if let Some(cache) = c.contrast_cache.get().filter(|cache| cache.key == key) {
        cache
    } else {
        let t = theme.tokens;
        let primary = [(t.text_primary,4.5),(t.text_secondary,4.5),(t.text_muted,4.5)];
        let mut side = primary.to_vec();
        side.extend([(t.chrome_icon,3.),(t.focus_ring,3.)]);
        let mut body = primary.to_vec();
        body.extend([(t.link,4.5),(t.quote_text,4.5),(t.caret,3.),(t.focus_ring,3.),
            (t.syntax_keyword,4.5),(t.syntax_string,4.5),(t.syntax_comment,4.5),
            (t.syntax_number,4.5),(t.syntax_function,4.5),(t.syntax_type,4.5),(t.syntax_operator,4.5)]);
        let sidebar = contrast_safe_opacity(t.surface,&side,plan.sidebar).unwrap_or(100);
        let mut editor = contrast_safe_opacity(t.canvas,&body,plan.editor).unwrap_or(100);
        if github {
            let colors = super::super::preview_style::GitHub::for_resolved(theme);
            let fg=[(rgb_of(colors.text_color()),4.5),(rgb_of(colors.muted_color()),4.5),
                (rgb_of(colors.link_color()),4.5)];
            editor=editor.max(contrast_safe_opacity(rgb_of(colors.background),&fg,plan.editor).unwrap_or(100));
        }
        let cache=ContrastCache { key, sidebar, editor };
        c.contrast_cache.set(Some(cache));
        cache
    };
    plan.sidebar=safe.sidebar; plan.editor=safe.editor; plan
}

fn safe_workspace(s: &State) -> bool {
    !s.settings.is_open() && !s.history.workbench.open() && s.pending_close.is_none()
        && !s.has_active_modal() && !s.file_picker_is_open() && !s.menu.is_open()
        && s.tab_rename.is_none() && s.history.naming.is_none()
        && !s.query.is_composing() && !s.replace_text.is_composing()
        && s.active_doc().is_none_or(|d| {
            !d.live_guarded() && (!d.resident() || !d.editor().is_composing())
                && !d.reading_position.outline_ui.filter.is_composing()
        })
}

pub(in crate::ui) fn evaluate(s: &State, cx: &Cx<State>, theme: ResolvedTheme) -> Frame {
    let c = s.slots.get(&STATE);
    let pref = c.store.current();
    // The ordinary Solid path never computes contrast, schedules material
    // observations or alters default animation. A transition from a previously
    // selected material must still run the policy once to clear the host/status.
    if pref.choice == MaterialChoice::Solid && c.last_request == NativeMaterial::None
        && c.latest.get().is_none_or(|o| o.preference.choice == MaterialChoice::Solid)
    {
        return Frame::ordinary();
    }
    // Never recreate a native window while the fast CPU first frame is in flight,
    // while on a software adapter, or before deferred startup work has finished.
    let settled = s.startup_state().stage() == crate::startup::StartupStage::Stage3InteractiveReady;
    let hardware = cx.renderer_kind() == RendererKind::Gpu && cx.render_tier() == Some(RenderTier::HardwareGpu);
    let actual = observed(cx.window_backdrop());
    let state = if c.last_request == NativeMaterial::MacGlass && c.platform == MaterialPlatform::MacOs {
        HostMaterialState::MacNodeRequested
    } else if actual != NativeMaterial::None { HostMaterialState::Accepted(actual) }
    else { HostMaterialState::None };
    let facts = HostMaterialFacts {
        platform: c.platform, gpu: settled && hardware,
        reduced_transparency: cx.system_reduced_transparency(),
        high_contrast: theme.high_contrast || cx.system_increased_contrast() || cx.system_contrast().is_some(),
        foreground: cx.window_focused(), state,
    };
    let plan = protect_contrast(c,MaterialPlan::resolve(pref,facts),theme,
        s.preview_style.selected() == nomder_core::preview_style::Style::GitHub);
    // Applying changes only from the ordinary workspace avoids replacing a
    // native host under a drag in Settings or while history/modal owns focus.
    // Accessibility is still painted opaque immediately.
    let can_request = settled && hardware && safe_workspace(s)
        && (plan.target == NativeMaterial::None || facts.foreground);
    let observation = Observation { revision: c.store.revision(), preference: pref, plan, can_request };
    if c.latest.replace(Some(observation)) != Some(observation) {
        c.pending.set(Some(observation));
        if let Some(wake) = &c.wake { wake(); }
    }
    Frame { plan: Some(plan) }
}

/// Consumes a changed observation from view; existing poll is not armed by us
/// on idle. Native commands are deduplicated by target and persisted revision.
pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.slots.peek(&STATE).pending.get().is_none() { return false; }
    let workspace_ready = safe_workspace(s) && s.startup_state().stage() == crate::startup::StartupStage::Stage3InteractiveReady;
    let c = s.slots.poll_mut(&STATE);
    let Some(o) = c.pending.take() else { return false; };
    app_log::app_log!(Level::Info, "material", "observed_policy",
        "choice" => Value::Code(o.preference.choice.id()),
        "target" => Value::Code(native_code(o.plan.target)),
        "status" => Value::Code(o.plan.status.code()),
        "sidebar" => Value::Count(o.plan.sidebar.into()),
        "editor" => Value::Count(o.plan.editor.into()),
        "revision" => Value::Count(o.revision)
    );
    let next=o.plan.target;
    let last=c.last_request;
    if !workspace_ready || !o.can_request || next==last { return false; }
    // Ensure an earlier observation cannot be used after a new preference save.
    if o.revision != c.store.revision() { return false; }
    c.last_request=next;
    tx.instant();
    if next == NativeMaterial::MacGlass {
        tx.set_window_transparent(true);
    } else {
        tx.set_window_backdrop(backdrop(next));
        if next == NativeMaterial::None { tx.set_window_transparent(false); }
    }
    app_log::app_log!(Level::Info, "material", "request",
        "target" => Value::Code(native_code(next)), "revision" => Value::Count(o.revision));
    s.slots.touch(&STATE);
    true
}

/// Avoid fading through a stale background when the compositor or policy
/// has revoked transparency. Does not modify glyph opacity or layout.
pub(crate) fn surface(s: &State, e: El) -> El {
    let c = s.slots.peek(&STATE);
    if c.store.current().choice != MaterialChoice::Solid
        || c.last_request != NativeMaterial::None
    { e.motion(rune::Spring::NONE) } else { e }
}
