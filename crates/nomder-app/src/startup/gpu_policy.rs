//! Platform-explicit GPU presentation & handover policy for staged startup (#176).
//!
//! Coordinates with #86 (Windows ARM64 Adreno X2-85 white-frame flash on CPU-first
//! handover):
//! - Windows (x64 and ARM64) opens on a CPU first frame again (`CpuFirst::Auto`, as
//!   OpenCode does on the same stack) with `ResizeSync::On`, and hands over to the GPU in
//!   the background. The flash came from DirectComposition showing the opaque GPU visual
//!   before DWM had latched its first frame; the vendored Rune patch
//!   `patches/rune-handover-staged-reveal.patch` stages that first reveal.
//! - Kill-switch: `RUNE_CPU_FIRST=0` (or `off`) returns to the pure GPU first frame
//!   of PR #88; `RUNE_HANDOVER_STAGED_REVEAL=0` keeps CPU-first but commits the hand-over
//!   directly (the pre-fix behaviour), for A/B captures on real hardware.
//! - Linux and macOS use Rune's native GPU-first presentation (`CpuFirst::Off`,
//!   `ResizeSync::Off`).
//! - Never adds arbitrary sleeps or disables GPU rendering.

use crate::workspace::State;
use rune::App;

/// Windows first-frame strategy on every architecture: a CPU first frame, then a staged
/// hand-over to the GPU (#86). `RUNE_CPU_FIRST=0` restores the pure GPU first frame.
pub(crate) const WINDOWS_CPU_FIRST: rune::CpuFirst = rune::CpuFirst::Auto;

/// Logical platform target for GPU presentation policy selection.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PlatformTarget {
    WindowsArm64,
    WindowsX64,
    Linux,
    MacOs,
    Other,
}

impl PlatformTarget {
    pub(crate) fn current() -> Self {
        #[cfg(all(target_os = "windows", target_arch = "aarch64"))]
        {
            Self::WindowsArm64
        }
        #[cfg(all(target_os = "windows", not(target_arch = "aarch64")))]
        {
            Self::WindowsX64
        }
        #[cfg(target_os = "linux")]
        {
            Self::Linux
        }
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            Self::Other
        }
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::WindowsArm64 => "windows_arm64",
            Self::WindowsX64 => "windows_x64",
            Self::Linux => "linux",
            Self::MacOs => "macos",
            Self::Other => "other",
        }
    }
}

/// Outcome of the startup presentation / GPU handover lifecycle.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HandoverOutcome {
    /// Window opened directly on GPU (`CpuFirst::Off`); no CPU->GPU handover needed.
    NotApplicableDirectGpu,
    /// CPU-first was requested via override; GPU handover pending.
    Pending,
    /// CPU-first successfully handed over to native GPU rendering.
    HandedOverToGpu,
    /// GPU initialization failed or `CpuFirst::Only` was requested; running on CPU fallback.
    FallbackCpuOnly,
}

impl HandoverOutcome {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::NotApplicableDirectGpu => "direct_gpu",
            Self::Pending => "pending",
            Self::HandedOverToGpu => "handed_over_gpu",
            Self::FallbackCpuOnly => "fallback_cpu_only",
        }
    }
}

/// Resolved presentation & resize-sync policy for the current platform and environment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GpuPolicy {
    pub(crate) target: PlatformTarget,
    pub(crate) default_cpu_first: rune::CpuFirst,
    pub(crate) effective_cpu_first: rune::CpuFirst,
    pub(crate) resize_sync: rune::ResizeSync,
    pub(crate) arm64_safe_fallback: bool,
    pub(crate) env_override: Option<rune::CpuFirst>,
}

impl GpuPolicy {
    pub(crate) fn current() -> Self {
        let env = std::env::var("RUNE_CPU_FIRST").ok();
        Self::for_target(PlatformTarget::current(), env.as_deref())
    }

    pub(crate) fn for_target(target: PlatformTarget, env_cpu_first: Option<&str>) -> Self {
        let (default_cpu_first, resize_sync) = match target {
            PlatformTarget::WindowsArm64 | PlatformTarget::WindowsX64 => {
                (WINDOWS_CPU_FIRST, rune::ResizeSync::On)
            }
            PlatformTarget::Linux | PlatformTarget::MacOs | PlatformTarget::Other => {
                (rune::CpuFirst::Off, rune::ResizeSync::Off)
            }
        };
        let env_override = env_cpu_first.and_then(parse_cpu_first_env);
        let effective_cpu_first = env_override.unwrap_or(default_cpu_first);
        // The PR #88 pure-GPU fallback is now only the `RUNE_CPU_FIRST=0` kill-switch.
        let arm64_safe_fallback = target == PlatformTarget::WindowsArm64
            && effective_cpu_first == rune::CpuFirst::Off;
        Self {
            target,
            default_cpu_first,
            effective_cpu_first,
            resize_sync,
            arm64_safe_fallback,
            env_override,
        }
    }

    pub(crate) fn initial_handover_outcome(&self) -> HandoverOutcome {
        match self.effective_cpu_first {
            rune::CpuFirst::Off => HandoverOutcome::NotApplicableDirectGpu,
            rune::CpuFirst::Only => HandoverOutcome::FallbackCpuOnly,
            rune::CpuFirst::Auto | rune::CpuFirst::Gpu => HandoverOutcome::Pending,
            _ => HandoverOutcome::Pending,
        }
    }

    pub(crate) fn policy_code(&self) -> &'static str {
        if let Some(over) = self.env_override {
            return match over {
                rune::CpuFirst::Off => "env_override_off",
                rune::CpuFirst::Only => "env_override_only",
                rune::CpuFirst::Auto => "env_override_auto",
                rune::CpuFirst::Gpu => "env_override_gpu",
                _ => "env_override_other",
            };
        }
        match self.target {
            PlatformTarget::WindowsArm64 => "win_arm64_cpu_first_staged",
            PlatformTarget::WindowsX64 => "win_x64_cpu_first_staged",
            PlatformTarget::Linux => "linux_gpu_first",
            PlatformTarget::MacOs => "macos_gpu_first",
            PlatformTarget::Other => "other_gpu_first",
        }
    }

    pub(crate) fn cpu_first_code(&self) -> &'static str {
        match self.effective_cpu_first {
            rune::CpuFirst::Off => "off",
            rune::CpuFirst::Only => "only",
            rune::CpuFirst::Auto => "auto",
            rune::CpuFirst::Gpu => "gpu",
            _ => "other",
        }
    }

    pub(crate) fn resize_sync_code(&self) -> &'static str {
        match self.resize_sync {
            rune::ResizeSync::On => "on",
            rune::ResizeSync::Off => "off",
            rune::ResizeSync::Auto => "auto",
            _ => "other",
        }
    }
}

/// Mirrors Rune's `RUNE_CPU_FIRST` parsing so Nomder's diagnostics agree with Rune.
pub(crate) fn parse_cpu_first_env(raw: &str) -> Option<rune::CpuFirst> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "0" | "off" => Some(rune::CpuFirst::Off),
        "only" => Some(rune::CpuFirst::Only),
        "auto" => Some(rune::CpuFirst::Auto),
        "gpu" | "prefer-gpu" => Some(rune::CpuFirst::Gpu),
        _ => None,
    }
}

/// Native window chrome scheme for a saved Nomder appearance, applied before the window
/// exists so the first frame and DWM's window chrome already match the saved theme (#86).
pub(crate) fn launch_color_scheme(
    appearance: nomder_core::theme::AppearancePreference,
) -> rune::ColorScheme {
    use nomder_core::theme::AppearancePreference;
    match appearance {
        AppearancePreference::System => rune::ColorScheme::System,
        AppearancePreference::Light => rune::ColorScheme::Light,
        AppearancePreference::Dark => rune::ColorScheme::Dark,
    }
}

#[cfg(target_os = "windows")]
thread_local! {
    static NATIVE_SCHEME: std::cell::Cell<Option<rune::ColorScheme>> = const { std::cell::Cell::new(None) };
}

/// Keeps the native window chrome scheme in step with the effective Nomder appearance
/// (including a live theme preview) after launch. Windows only; a no-op elsewhere.
pub(crate) fn sync_native_color_scheme(s: &State, tx: &mut rune::Tx) {
    #[cfg(target_os = "windows")]
    {
        let want = launch_color_scheme(s.theme.effective_preference().appearance);
        if NATIVE_SCHEME.with(|c| c.replace(Some(want))) != Some(want) {
            tx.set_color_scheme(want);
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = (s, tx);
}

/// Apply platform presentation settings to the Rune `App`.
///
/// On Windows (both x64 and ARM64), applies `default_cpu_first` (`CpuFirst::Auto`),
/// `resize_sync(ResizeSync::On)` and the saved appearance as the launch color scheme.
/// Rune itself honors `RUNE_CPU_FIRST` on top of this builder default.
pub(crate) fn desktop_presentation(app: App<State>, policy: &GpuPolicy) -> App<State> {
    #[cfg(target_os = "windows")]
    let app = {
        let scheme = launch_color_scheme(
            nomder_core::theme::ThemeState::load_user().committed().appearance,
        );
        NATIVE_SCHEME.with(|c| c.set(Some(scheme)));
        app.cpu_first(policy.default_cpu_first)
            .resize_sync(policy.resize_sync)
            .color_scheme(scheme)
    };
    #[cfg(not(target_os = "windows"))]
    let _ = policy;
    app
}
