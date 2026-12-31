//! Presentation only. Keys, callbacks and preferences stay with their owners.
use super::{settings_route::Section, theme::Palette};
use crate::workspace::State;
use rune::{Color, Cursor, El, Icon, Tx, col, el, icon, row, text};
use rune_kit::{Kit, glyphs};

fn name(section: Section) -> &'static str {
    match section {
        Section::Appearance => "Appearance",
        Section::Editing => "Editing & recovery",
        Section::Images => "Images & privacy",
        Section::FileAssociations => "File associations",
        Section::System => "System",
        Section::About => "About",
    }
}

// Keep the settings path visible while the form scrolls, independent of navigation.
pub(super) fn page_title(section: Section, k: &Kit, p: &Palette) -> El {
    row()
        .key("settings-section-header")
        .w_full()
        .min_h(42.)
        .px(16.)
        .items_center()
        .gap(7.)
        .border_sides([0., 0., 1., 0.], p.divider)
        .child(text("Settings").font(k.ty.ui).color(k.c.text_muted))
        .child(icon(&glyphs::CHEVRON_RIGHT, 12.).color(k.c.icon_muted))
        .child(
            text(name(section))
                .key("settings-section-title")
                .role("heading")
                .font(k.ty.body_medium)
                .color(k.c.text_base),
        )
}

static BACK_ARROW: Icon = Icon {
    name: "nomder-settings-back-arrow",
    view: 24.,
    body: r#"<path d="M19 12H5m7-7-7 7 7 7" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

fn back_button(k: &Kit, back: fn(&mut State, &mut Tx)) -> El {
    row()
        .key("settings-back")
        .w_full()
        .label("Back to app")
        .help("Back to app (Esc)")
        .role("button")
        .focusable(true)
        .cursor(Cursor::Pointer)
        .items_center()
        .h(34.)
        .px(9.)
        .gap(7.)
        .radius(5.)
        .hover(k.c.hover)
        .press(k.c.pressed)
        .child(icon(&BACK_ARROW, 15.).color(k.c.icon_muted))
        .child(
            text("Back to app")
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        )
        .on_press(back)
}

pub(super) fn navigation(
    s: &State,
    k: &Kit,
    p: &Palette,
    compact: bool,
    back: fn(&mut State, &mut Tx),
) -> El {
    let mut list = if compact {
        row().w_full().gap(3.).flex_wrap()
    } else {
        col().w_full().gap(2.)
    };
    let rows = [
        (
            "settings-appearance",
            Section::Appearance,
            "Appearance",
            &glyphs::EYE,
        ),
        (
            "settings-editing",
            Section::Editing,
            "Editing",
            &glyphs::CURSOR_TEXT,
        ),
        ("settings-images", Section::Images, "Images", &glyphs::LOCK),
        (
            "settings-file-associations",
            Section::FileAssociations,
            "Associations",
            &glyphs::FILE,
        ),
        ("settings-system", Section::System, "System", &glyphs::INFO),
        ("settings-about", Section::About, "About", &glyphs::SPARKLE),
    ];
    for (id, sec, short, glyph) in rows {
        let active = sec == s.settings.section;
        let label = if compact { short } else { name(sec) };
        let mut item = row()
            .key(id)
            .role("button")
            .label(name(sec))
            .focusable(true)
            .cursor(Cursor::Pointer)
            .items_center()
            .gap(8.)
            .px(if compact { 8. } else { 10. })
            .h(30.)
            .radius(5.)
            .fill(if active {
                k.c.info.bg
            } else {
                Color::TRANSPARENT
            })
            .hover(k.c.hover)
            .press(k.c.pressed)
            .on_press(move |s: &mut State| {
                s.font_picker.dismiss();
                super::theme::material::cancel_draft(s);
                s.settings.select(sec);
                #[cfg(any(target_os = "windows", test))]
                if sec == Section::FileAssociations {
                    // Read the current registration each time the section opens.
                    super::file_associations::load(s);
                }
            });
        if !compact {
            item = item.w_full().child(icon(glyph, 16.).color(if active {
                k.c.info.fg
            } else {
                k.c.icon_muted
            }));
        }
        if active {
            item = item.description_static("Selected");
        }
        list = list.child(
            item.child(
                text(label)
                    .font(if active { k.ty.ui_medium } else { k.ty.ui })
                    .color(if active { k.c.info.fg } else { k.c.text_base }),
            ),
        );
    }
    let nav = col().key("settings-navigation").fill(p.sidebar);
    let back = back_button(k, back);
    if compact {
        nav.w_full().px(9.).py(6.).gap(4.).child(back).child(list)
    } else {
        nav.w(200.)
            .min_w(200.)
            .h_full()
            .px(6.)
            .pt(6.)
            .gap(7.)
            .child(back)
            .child(list)
    }
}

pub(super) fn group(k: &Kit, label: &str) -> El {
    row()
        .w_full()
        .pt(11.)
        .pb(1.)
        .items_center()
        .gap(10.)
        .child(
            text(label.to_owned())
                .font(k.ty.body_medium)
                .color(k.c.text_base),
        )
        .child(el().h(1.).grow(1.).fill(k.c.border_muted))
}

pub(super) fn field(k: &Kit, label: &str, control: El, stacked: bool) -> El {
    let title = text(label.to_owned()).font(k.ty.ui).color(k.c.text_base);
    if stacked {
        col()
            .w_full()
            .gap(4.)
            .child(title)
            .child(row().w_full().min_w(0.).child(control))
    } else {
        row()
            .w_full()
            .min_h(32.)
            .items_center()
            .gap(12.)
            .child(el().w(119.).child(title))
            .child(row().grow(1.).min_w(0.).items_center().child(control))
    }
}

pub(super) fn segments(k: &Kit) -> El {
    row()
        .items_center()
        .gap(2.)
        .padding(2.)
        .radius(6.)
        .fill(k.c.layer_02)
        .border(1., k.c.border_muted)
}

pub(super) fn action(k: &Kit, control: El) -> El {
    row().child(control.py(5.).border(1., k.c.border_base))
}
