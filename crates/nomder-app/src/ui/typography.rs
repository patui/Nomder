//! Scoped typography. Document sizing never changes the window's UI/DPI scale.
use super::{controls::button, reading_position, settings, settings_layout as form};
use crate::workspace::{EditorReflow, Mode, State};
use nomder_core::appearance::{
    EDITOR_DEFAULT, EDITOR_MAX, EDITOR_MIN, PREVIEW_DEFAULT, PREVIEW_MAX, PREVIEW_MIN, Preferences,
    family_name,
};
use rune::{El, Key, KeyEvent, TextEdit, TextStyle, Tx, row, text, text_input, tok::Family};
use rune_kit::Kit;

pub(super) fn font(name: &str, fallback: Family) -> Family {
    if name.is_empty() {
        return fallback;
    }
    // Rune resolves installed families lazily and continues using its normal per-script
    // fallback. An absent editor face must fall back to monospace, not the sans slot.
    let generic = if fallback == Family::Mono {
        "ui-monospace"
    } else {
        "ui-sans-serif"
    };
    Family::try_intern(&format!("\"{name}\", {generic}")).unwrap_or(fallback)
}

pub(super) fn editor_style(p: &Preferences) -> TextStyle {
    let size = f32::from(p.editor_size);
    TextStyle::new(size, 400.)
        .family(font(&p.editor_family, Family::Mono))
        .lh(size * (19. / 13.))
}

pub(super) fn literal_style(p: &Preferences) -> TextStyle {
    let zoom = f32::from(p.preview_percent) / 100.;
    TextStyle::new(12. * zoom, 400.)
        .lh(17. * zoom)
        .family(font(&p.preview_family, Family::Mono))
}
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Target {
    Editor,
    Preview,
}
#[derive(Clone, Copy)]
enum Step {
    Smaller,
    Larger,
    Reset,
}

fn apply(s: &mut State, next: Preferences) {
    let previous = s.appearance.current();
    let editor_changed =
        previous.editor_size != next.editor_size || previous.editor_family != next.editor_family;
    let preview_changed = previous.preview_percent != next.preview_percent
        || previous.preview_family != next.preview_family;
    if !editor_changed && !preview_changed && s.status.is_empty() {
        return;
    }
    // Capture editor source coordinates before Rune re-wraps with new glyph widths.
    if editor_changed {
        for d in &mut s.docs {
            if d.mode.editor() && d.scroll_sync.editor_reflow.is_none() {
                let pos = d.scroll_sync.positions[0];
                if pos.offset[1] > 0.5 {
                    let anchor = if d.mode == Mode::Split || d.edit.text.len() <= 256 * 1024 {
                        d.scroll_sync.source.read_anchor_at(pos.offset[1])
                    } else {
                        None
                    };
                    d.scroll_sync.editor_reflow = Some(EditorReflow {
                        anchor,
                        fraction: pos.offset[1] / pos.max[1].max(1.),
                    });
                }
            }
        }
    }
    if preview_changed {
        for d in &mut s.docs {
            reading_position::prepare_reflow(d);
        }
    }
    s.status = match s.appearance.apply(next) {
        Ok(()) => String::new(),
        Err(error) => format!("Typography could not be saved: {error}"),
    };
}

fn font_apply(s: &mut State, target: Target) {
    let mut next = s.appearance.current().clone();
    let value = if target == Target::Editor {
        &s.editor_family_input.text
    } else {
        &s.preview_family_input.text
    };
    let value = match family_name(value) {
        Ok(value) => value.to_owned(),
        Err(error) => {
            s.status = error;
            return;
        }
    };
    match target {
        Target::Editor => next.editor_family = value,
        Target::Preview => next.preview_family = value,
    }
    apply(s, next);
}

fn step(s: &mut State, target: Target, step: Step) {
    let mut next = s.appearance.current().clone();
    match target {
        Target::Editor => {
            next.editor_size = match step {
                Step::Smaller => next.editor_size.saturating_sub(1).max(EDITOR_MIN),
                Step::Larger => next.editor_size.saturating_add(1).min(EDITOR_MAX),
                Step::Reset => EDITOR_DEFAULT,
            };
        }
        Target::Preview => {
            next.preview_percent = match step {
                Step::Smaller => next.preview_percent.saturating_sub(10).max(PREVIEW_MIN),
                Step::Larger => next.preview_percent.saturating_add(10).min(PREVIEW_MAX),
                Step::Reset => PREVIEW_DEFAULT,
            };
        }
    }
    apply(s, next);
}

pub(crate) fn keyboard(s: &mut State, ev: &KeyEvent, _: &mut Tx) -> bool {
    if s.settings.is_open()
        || s.menu
        || s.recent_menu
        || s.tab_context.is_some()
        || s.tab_rename.is_some()
        || s.pending_close.is_some()
        || s.viewing_image.is_some()
        || s.viewing_diagram.is_some()
        || s.find_open && s.query.focused
        || ev.mods.alt
    {
        return false;
    }
    let Some(d) = s.active_doc() else {
        return false;
    };
    let target = if d.mode.editor() && (d.edit.focused || !d.mode.preview()) {
        Target::Editor
    } else {
        Target::Preview
    };
    let step_ = if ev.is_command('+') || ev.is_command('=') {
        Step::Larger
    } else if ev.is_command('-') {
        Step::Smaller
    } else if ev.is_command('0') {
        Step::Reset
    } else {
        return false;
    };
    step(s, target, step_);
    true
}

pub(super) fn open_inputs(s: &mut State) {
    let p = s.appearance.current();
    s.editor_family_input = TextEdit::new(&p.editor_family);
    s.preview_family_input = TextEdit::new(&p.preview_family);
}

pub(super) fn options(mut body: El, s: &State, k: &Kit, stacked: bool) -> El {
    let p = s.appearance.current();
    for (id, target, title, default, value, field) in [
        (
            "editor",
            Target::Editor,
            "Editor",
            "Default monospace",
            format!("{} pt", p.editor_size),
            &s.editor_family_input,
        ),
        (
            "preview",
            Target::Preview,
            "Markdown preview",
            "Default preview font",
            format!("{}%", p.preview_percent),
            &s.preview_family_input,
        ),
    ] {
        let label = if target == Target::Editor {
            "Editor font family"
        } else {
            "Preview font family"
        };
        let font_input = text_input(field, k.ty.ui)
            .key(format!("settings-{id}-family"))
            .label(label)
            .single_line()
            .grow(1.)
            .min_w(0.)
            .h(30.)
            .px(8.)
            .py(5.)
            .placeholder(default, k.c.text_muted)
            .color(k.c.text_base)
            .fill(k.c.bg_base)
            .border(1., k.c.border_strong)
            .radius(4.)
            .on_edit(move |s: &mut State| {
                if target == Target::Editor {
                    &mut s.editor_family_input
                } else {
                    &mut s.preview_family_input
                }
            })
            .on_input_key(move |s: &mut State, ev, _| {
                if ev.key != Key::Enter {
                    return false;
                }
                font_apply(s, target);
                true
            });
        let action = |suffix: &str, title: &str, direction: Step| {
            button(
                format!("settings-{id}-{suffix}"),
                title,
                s.dark,
                move |s, _| step(s, target, direction),
            )
        };
        let fonts = row()
            .key(format!("settings-{id}-font-row"))
            .grow(1.)
            .min_w(0.)
            .max_w(375.)
            .items_center()
            .gap(7.)
            .child(font_input)
            .child(
                button(
                    format!("settings-{id}-font-apply"),
                    "Apply",
                    s.dark,
                    move |s, _| font_apply(s, target),
                )
                .py(5.)
                .border(1., k.c.border_base),
            );
        let stepper = row()
            .items_center()
            .border(1., k.c.border_base)
            .radius(5.)
            .child(
                action("smaller", "−", Step::Smaller)
                    .label(format!("{label}: decrease size"))
                    .py(5.),
            )
            .child(
                row().w(54.).justify_center().child(
                    text(value)
                        .key(format!("settings-{id}-value"))
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                ),
            )
            .child(
                action("larger", "+", Step::Larger)
                    .label(format!("{label}: increase size"))
                    .py(5.),
            );
        let sizes = row()
            .key(format!("settings-{id}-zoom-row"))
            .items_center()
            .gap(6.)
            .child(stepper)
            .child(action("reset", "Reset size", Step::Reset).py(5.));
        body = body
            .child(form::group(k, title))
            .child(form::field(k, "Font family", fonts, stacked))
            .child(form::field(
                k,
                if target == Target::Editor {
                    "Font size"
                } else {
                    "Zoom"
                },
                sizes,
                stacked,
            ));
    }
    let modifier = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    body.child(settings::hint(
        k,
        "Use an installed font name, or leave the field blank to use the default.",
    ))
    .child(settings::hint(
        k,
        &format!("{modifier} + Plus, Minus, or 0 resizes the pane you are using."),
    ))
}
