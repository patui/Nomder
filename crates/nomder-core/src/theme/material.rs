//! #301: persisted window-material preference and pure platform resolution.
//! No dependency on Rune, an OS handle, or document/editor state. Native
//! material support and actual activation are observations supplied by a host.
//! Solid is the backwards-compatible default; this is not itself a UI rollout.

use crate::{files::replace, recent::state_dir};
use super::{relative_luminance, Rgb};
use std::{fs, io::Read, path::{Path, PathBuf}};

const NAME: &str = "window-material-v1";
const HEADER: &str = "nomder-window-material-v1";
const MAX_BYTES: usize = 256;
pub const SIDEBAR_MIN: u8 = 60;
pub const EDITOR_MIN: u8 = 85;
pub const SIDEBAR_DEFAULT: u8 = 70;
pub const EDITOR_DEFAULT: u8 = 90;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum MaterialChoice {
    #[default]
    Solid,
    System,
    Mica,
    MicaAlt,
    Acrylic,
    Glass,
}
impl MaterialChoice {
    pub const ALL: [Self; 6] = [
        Self::Solid, Self::System, Self::Mica, Self::MicaAlt, Self::Acrylic, Self::Glass,
    ];
    pub const fn id(self) -> &'static str {
        match self {
            Self::Solid => "solid", Self::System => "system", Self::Mica => "mica",
            Self::MicaAlt => "mica_alt", Self::Acrylic => "acrylic", Self::Glass => "glass",
        }
    }
    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == raw)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MaterialPreference {
    pub choice: MaterialChoice,
    /// Requested tint coverage, not whole-window opacity. Text remains opaque.
    pub sidebar: u8,
    pub editor: u8,
}
impl Default for MaterialPreference {
    fn default() -> Self {
        Self { choice: MaterialChoice::Solid, sidebar: SIDEBAR_DEFAULT, editor: EDITOR_DEFAULT }
    }
}
impl MaterialPreference {
    pub fn normalized(self) -> Self {
        Self { choice: self.choice, sidebar: self.sidebar.clamp(SIDEBAR_MIN, 100),
            editor: self.editor.clamp(EDITOR_MIN, 100) }
    }
}

/// Kept separate from theme-v1 and appearance-v1 so a material preference
/// never alters existing theme/typography wire formats or their revisions.
#[derive(Debug, Default)]
pub struct MaterialStore {
    path: Option<PathBuf>,
    current: MaterialPreference,
    revision: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaterialPersist { Saved, Unchanged, InMemory }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MaterialWriteFailed;

impl MaterialStore {
    pub fn load_user() -> Self {
        state_dir().map(|base| Self::load(base.join(NAME))).unwrap_or_default()
    }
    pub fn load(path: PathBuf) -> Self {
        let current = read_bounded(&path).and_then(|raw| decode(&raw)).unwrap_or_default();
        Self { path: Some(path), current, revision: 0 }
    }
    pub fn current(&self) -> MaterialPreference { self.current }
    pub fn revision(&self) -> u64 { self.revision }
    pub fn has_storage(&self) -> bool { self.path.is_some() }
    /// Save first; publish in-memory state/revision only after success.
    pub fn apply(&mut self, next: MaterialPreference) -> Result<MaterialPersist, MaterialWriteFailed> {
        let next = next.normalized();
        if self.current == next { return Ok(MaterialPersist::Unchanged); }
        let outcome = if let Some(path) = &self.path {
            let parent = path.parent().ok_or(MaterialWriteFailed)?;
            if !parent.as_os_str().is_empty() { fs::create_dir_all(parent).map_err(|_| MaterialWriteFailed)?; }
            replace(path, encode(next).as_bytes(), false, || Ok(())).map_err(|_| MaterialWriteFailed)?;
            MaterialPersist::Saved
        } else { MaterialPersist::InMemory };
        self.current = next;
        self.revision = self.revision.wrapping_add(1);
        Ok(outcome)
    }
}

fn read_bounded(path: &Path) -> Option<Vec<u8>> {
    let mut raw = Vec::new();
    fs::File::open(path).ok()?.take((MAX_BYTES + 1) as u64).read_to_end(&mut raw).ok()?;
    (raw.len() <= MAX_BYTES).then_some(raw)
}
pub fn encode(pref: MaterialPreference) -> String {
    let pref = pref.normalized();
    format!("{HEADER}\nmaterial={}\nsidebar={}\neditor={}\n", pref.choice.id(), pref.sidebar, pref.editor)
}
pub fn decode(raw: &[u8]) -> Option<MaterialPreference> {
    if raw.len() > MAX_BYTES { return None; }
    let mut lines = std::str::from_utf8(raw).ok()?.lines();
    if lines.next()? != HEADER { return None; }
    // Reject partial, duplicate, unknown and out-of-range wire values in this
    // version. A corrupt value must not accidentally enable translucency.
    let choice = MaterialChoice::parse(lines.next()?.strip_prefix("material=")?)?;
    let sidebar = lines.next()?.strip_prefix("sidebar=")?.parse::<u8>().ok()?;
    let editor = lines.next()?.strip_prefix("editor=")?.parse::<u8>().ok()?;
    if lines.next().is_some() || !(SIDEBAR_MIN..=100).contains(&sidebar) || !(EDITOR_MIN..=100).contains(&editor) {
        return None;
    }
    Some(MaterialPreference { choice, sidebar, editor })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaterialPlatform { Windows, MacOs, Wayland, Other }
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NativeMaterial {
    #[default]
    None,
    Mica, MicaAlt, Acrylic, WaylandBlur, MacGlass,
}
impl MaterialChoice {
    /// Platform compatibility only. Host runtime may still refuse activation.
    pub fn target(self, platform: MaterialPlatform) -> NativeMaterial {
        use MaterialChoice as C;
        use MaterialPlatform as P;
        use NativeMaterial as N;
        match (self, platform) {
            (C::System | C::Mica, P::Windows) => N::Mica,
            (C::MicaAlt, P::Windows) => N::MicaAlt,
            (C::Acrylic, P::Windows) => N::Acrylic,
            (C::System | C::Glass, P::MacOs) => N::MacGlass,
            (C::System, P::Wayland) => N::WaylandBlur,
            _ => N::None,
        }
    }
}
/// A native backdrop acceptance is not a pixel observation. macOS's native
/// material node has a guaranteed opaque themed fallback, so distinguish its
/// requested state from observed whole-window activation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostMaterialState { None, Accepted(NativeMaterial), MacNodeRequested }
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HostMaterialFacts {
    pub platform: MaterialPlatform,
    pub gpu: bool,
    pub reduced_transparency: bool,
    pub high_contrast: bool,
    pub foreground: bool,
    pub state: HostMaterialState,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaterialStatus {
    Solid, Unsupported, Accessibility, CpuFallback, Unfocused, AwaitingAcceptance,
    WholeWindowAccepted, MacNodeRequested,
}
impl MaterialStatus {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Solid => "solid", Self::Unsupported => "unsupported",
            Self::Accessibility => "accessibility", Self::CpuFallback => "cpu_fallback",
            Self::Unfocused => "unfocused", Self::AwaitingAcceptance => "awaiting_acceptance",
            Self::WholeWindowAccepted => "whole_window_accepted", Self::MacNodeRequested => "mac_node_requested",
        }
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MaterialPlan {
    /// Desired native material after platform and policy checks.
    pub target: NativeMaterial,
    /// Independent tint coverage. 100 for both until acceptable host state.
    pub sidebar: u8,
    pub editor: u8,
    pub status: MaterialStatus,
}
impl MaterialPlan {
    fn opaque(target: NativeMaterial, status: MaterialStatus) -> Self {
        Self { target, sidebar: 100, editor: 100, status }
    }
    pub fn resolve(pref: MaterialPreference, host: HostMaterialFacts) -> Self {
        use MaterialStatus as S;
        use NativeMaterial as N;
        let p = pref.normalized();
        if p.choice == MaterialChoice::Solid { return Self::opaque(N::None, S::Solid); }
        if host.reduced_transparency || host.high_contrast {
            return Self::opaque(N::None, S::Accessibility);
        }
        let target = p.choice.target(host.platform);
        if target == N::None { return Self::opaque(N::None, S::Unsupported); }
        if !host.gpu { return Self::opaque(N::None, S::CpuFallback); }
        // DWM may return an accepted backdrop while rendering solid on blur.
        // Retain the requested host material without forcing window recreation.
        if matches!(host.platform, MaterialPlatform::Windows) && !host.foreground {
            return Self::opaque(target, S::Unfocused);
        }
        let status = match (target, host.state) {
            (N::MacGlass, HostMaterialState::MacNodeRequested) => S::MacNodeRequested,
            (N::MacGlass, _) => return Self::opaque(target, S::AwaitingAcceptance),
            (target, HostMaterialState::Accepted(actual)) if target == actual => S::WholeWindowAccepted,
            _ => return Self::opaque(target, S::AwaitingAcceptance),
        };
        Self { target, sidebar: p.sidebar, editor: p.editor, status }
    }
}

/// Conservative tint opacity floor over unknown desktop pixels. Compute both
/// encoded sRGB and linear-light composition extrema and reject any luminance
/// interval crossing a foreground's own luminance. This bounds ordinary SDR
/// foreground contrast; it is not a replacement for actual compositor tests
/// (HDR, platform tint, disabled controls, selection and text AA may differ).
/// None means even the opaque semantic pair fails the requirement.
pub fn contrast_safe_opacity(background: Rgb, foregrounds: &[(Rgb, f64)], requested: u8) -> Option<u8> {
    let base = relative_luminance(background);
    for opacity in requested.min(100)..=100 {
        let a = f64::from(opacity) / 100.;
        let scaled = |channel: u8, white: bool| -> u8 {
            let endpoint = if white { 255. } else { 0. };
            let v = f64::from(channel)*a + endpoint*(1.-a);
            if white { v.ceil() as u8 } else { v.floor() as u8 }
        };
        let low_rgb = Rgb::new(scaled(background.r, false), scaled(background.g, false), scaled(background.b, false));
        let high_rgb = Rgb::new(scaled(background.r, true), scaled(background.g, true), scaled(background.b, true));
        let low = relative_luminance(low_rgb).min(a*base);
        let high = relative_luminance(high_rgb).max(a*base + 1.-a);
        let safe = foregrounds.iter().all(|&(color, ratio)| {
            let fg = relative_luminance(color);
            let worst = if fg < low { (low+0.05)/(fg+0.05) }
                else if fg > high { (fg+0.05)/(high+0.05) }
                else { 1. };
            ratio.is_finite() && worst + 1e-12 >= ratio
        });
        if safe { return Some(opacity); }
    }
    None
}

#[cfg(test)]
mod tests;
