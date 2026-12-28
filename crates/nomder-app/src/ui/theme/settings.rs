//! Appearance theme controls rendered inside Settings -> Appearance (#227).
use super::swatch_colors;
use crate::ui::{controls::button, settings_layout as form};
use crate::workspace::State;
use nomder_core::theme::{AppearancePreference, ContrastPreference, ThemeId};
use rune::{Cursor, El, Tx, el, row, text};
use rune_kit::Kit;

fn choice(
    key: &'static str,
    label: &'static str,
    selected: bool,
    s: &State,
    k: &Kit,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let b = button(key, label, s.is_dark(), f)
        .label(label)
        .px(12.)
        .py(4.)
        .radius(4.);
    if selected {
        b.fill(k.c.bg_base)
            .border(1., k.c.border_strong)
            .description_static("Selected")
    } else {
        b
    }
}

fn swatch_key(id: ThemeId) -> &'static str {
    match id {
        ThemeId::Neutral => "settings-theme-neutral",
        ThemeId::Warm => "settings-theme-warm",
        ThemeId::Matcha => "settings-theme-matcha",
        ThemeId::Tide => "settings-theme-tide",
    }
}

fn swatch(id: ThemeId, selected: bool, s: &State, k: &Kit) -> El {
    let resolved = s.theme.resolved();
    let (canvas, surface, accent) = swatch_colors(id, resolved.dark, resolved.high_contrast);
    let chip = row()
        .gap(2.)
        .items_center()
        .child(el().w(8.).h(8.).radius(2.).fill(canvas).border(1., k.c.border_base))
        .child(el().w(8.).h(8.).radius(2.).fill(surface).border(1., k.c.border_base))
        .child(el().w(8.).h(8.).radius(2.).fill(accent));
    let mut b = row()
        .key(swatch_key(id))
        .role("button")
        .label(id.label())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .items_center()
        .gap(6.)
        .px(10.)
        .py(4.)
        .radius(4.)
        .hover(k.c.hover)
        .press(k.c.pressed)
        .child(chip)
        .child(text(id.label()).font(k.ty.ui).color(k.c.text_base))
        .on_hover_change(move |s: &mut State, hovered, tx| {
            if hovered {
                let mut pref = s.theme.committed();
                pref.theme = id;
                s.preview_theme(pref);
                crate::ui::motion::begin_theme_transition(s, tx);
            } else if s.theme.is_previewing() && s.theme.effective_preference().theme == id {
                s.cancel_theme_preview();
                crate::ui::motion::begin_theme_transition(s, tx);
            }
        })
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            s.apply_theme_id(id);
            crate::ui::motion::begin_theme_transition(s, tx);
        });
    if selected {
        b = b
            .fill(k.c.bg_base)
            .border(1., k.c.border_strong)
            .description_static("Selected");
    }
    crate::ui::motion::press_feedback(b)
}

pub(crate) fn display_controls(body: El, s: &State, k: &Kit, stacked: bool) -> El {
    let eff = s.theme.effective_preference();
    let appearance = form::segments(k)
        .child(choice(
            "settings-system-theme",
            "System",
            eff.appearance == AppearancePreference::System,
            s,
            k,
            |s, tx| {
                s.apply_appearance(AppearancePreference::System);
                crate::ui::motion::begin_theme_transition(s, tx);
            },
        ))
        .child(choice(
            "settings-light",
            "Light",
            eff.appearance == AppearancePreference::Light,
            s,
            k,
            |s, tx| {
                s.apply_appearance(AppearancePreference::Light);
                crate::ui::motion::begin_theme_transition(s, tx);
            },
        ))
        .child(choice(
            "settings-dark",
            "Dark",
            eff.appearance == AppearancePreference::Dark,
            s,
            k,
            |s, tx| {
                s.apply_appearance(AppearancePreference::Dark);
                crate::ui::motion::begin_theme_transition(s, tx);
            },
        ));
    let mut palettes = form::segments(k);
    for id in ThemeId::ALL {
        palettes = palettes.child(swatch(id, eff.theme == id, s, k));
    }
    let contrast = form::segments(k)
        .child(choice(
            "settings-contrast-system",
            "System",
            eff.contrast == ContrastPreference::System,
            s,
            k,
            |s, tx| {
                s.apply_contrast(ContrastPreference::System);
                crate::ui::motion::begin_theme_transition(s, tx);
            },
        ))
        .child(choice(
            "settings-contrast-standard",
            "Standard",
            eff.contrast == ContrastPreference::Standard,
            s,
            k,
            |s, tx| {
                s.apply_contrast(ContrastPreference::Standard);
                crate::ui::motion::begin_theme_transition(s, tx);
            },
        ))
        .child(choice(
            "settings-contrast-high",
            "High",
            eff.contrast == ContrastPreference::High,
            s,
            k,
            |s, tx| {
                s.apply_contrast(ContrastPreference::High);
                crate::ui::motion::begin_theme_transition(s, tx);
            },
        ));
    let reset = button("settings-theme-reset", "Reset theme", s.is_dark(), |s, tx| {
        s.reset_theme();
        crate::ui::motion::begin_theme_transition(s, tx);
    })
    .disabled(s.theme.committed().is_default() && !s.theme.is_previewing());
    body.child(form::group(k, "Display"))
        .child(form::field(k, "Interface theme", appearance, stacked))
        .child(form::field(k, "Theme palette", palettes, stacked))
        .child(form::field(k, "Contrast", contrast, stacked))
        .child(form::action(k, reset))
}
