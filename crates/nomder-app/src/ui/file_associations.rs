use super::theme::Palette;
use crate::workspace::State;
use nomder_platform::file_associations::{EXTENSIONS, Registration};
use rune::{El, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit};

#[derive(Debug)]
pub(crate) struct Panel {
    registration: Result<Registration, String>,
    note: Option<String>,
}

/// Reads the current registration when the File associations section opens.
pub(super) fn load(s: &mut State) {
    s.association_panel = Some(Panel {
        registration: read_status(),
        note: None,
    });
}

#[cfg(all(target_os = "windows", not(test)))]
fn read_status() -> Result<Registration, String> {
    nomder_platform::file_associations::status().map_err(|err| err.to_string())
}

#[cfg(test)]
fn read_status() -> Result<Registration, String> {
    Ok(Registration::Absent)
}

fn change_registration(s: &mut State, enable: bool) {
    let Some(panel) = s.association_panel.as_mut() else {
        return;
    };
    #[cfg(all(target_os = "windows", not(test)))]
    let result = if enable {
        nomder_platform::file_associations::register()
    } else {
        nomder_platform::file_associations::unregister()
    };
    #[cfg(test)]
    let result: std::io::Result<()> = Ok(());
    #[cfg(all(target_os = "windows", not(test)))]
    {
        panel.registration = read_status();
    }
    #[cfg(test)]
    {
        panel.registration = Ok(if enable {
            Registration::Current
        } else {
            Registration::Absent
        });
    }
    panel.note = Some(match result {
        Ok(()) if enable => "Added to Open with. Your default app was not changed.".into(),
        Ok(()) => "Removed Nomder's Open with registration.".into(),
        Err(err) => format!("Couldn't update Open with: {err}"),
    });
}

fn open_default_apps(s: &mut State) {
    let Some(panel) = s.association_panel.as_mut() else {
        return;
    };
    #[cfg(all(target_os = "windows", not(test)))]
    let result = nomder_platform::file_associations::open_settings(matches!(
        panel.registration,
        Ok(Registration::Current | Registration::Partial)
    ));
    #[cfg(test)]
    let result: std::io::Result<()> = Ok(());
    panel.note = Some(match result {
        Ok(()) => "Choose the default app for each extension in Windows Settings.".into(),
        Err(err) => format!("{err}. Open Settings → Apps → Default apps manually."),
    });
}

/// Inline controls for the File associations settings section (no dialog).
pub(super) fn section(s: &State, k: &Kit) -> El {
    let Some(panel) = &s.association_panel else {
        return col().key("association-body").w_full();
    };
    let palette = Palette::new(s.dark);
    let (status, indicator, description) = match &panel.registration {
        Ok(Registration::Current) => (
            "Added to Open with",
            k.c.success.fg,
            "This copy of Nomder is available in File Explorer.".into(),
        ),
        Ok(Registration::Absent) => (
            "Not added to Open with",
            k.c.text_faint,
            "Add Nomder as an option in File Explorer.".into(),
        ),
        Ok(Registration::Partial) => (
            "Registration incomplete",
            k.c.warning.fg,
            "Add Nomder again to repair this registration.".into(),
        ),
        Ok(Registration::OtherCopy) => (
            "Another copy is registered",
            k.c.warning.fg,
            "Adding this copy replaces the previous Nomder registration.".into(),
        ),
        Err(err) => ("Status unavailable", k.c.danger.fg, err.clone()),
    };
    let mut extensions = row().w_full().gap(6.).flex_wrap();
    for extension in EXTENSIONS {
        extensions = extensions.child(
            el().px(8.).py(3.).radius(4.).fill(k.c.layer_02).child(
                text(extension)
                    .font(k.ty.small_medium)
                    .color(k.c.text_muted),
            ),
        );
    }

    let mut status_card = col()
        .key("association-status-card")
        .w_full()
        .padding(12.)
        .gap(5.)
        .radius(8.)
        .fill(palette.sidebar)
        .border(1., palette.divider)
        .child(
            row()
                .items_center()
                .gap(8.)
                .child(el().size(7., 7.).radius(4.).fill(indicator).a11y_hidden())
                .child(
                    text(status)
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .wrap(),
                ),
        )
        .child(
            text(description)
                .font(k.ty.small)
                .color(k.c.text_muted)
                .wrap_anywhere()
                .w_full(),
        );

    let mut actions = row().gap(8.).w_full().flex_wrap();
    if !matches!(panel.registration, Ok(Registration::Current) | Err(_)) {
        let label = match panel.registration {
            Ok(Registration::Partial) => "Repair registration",
            Ok(Registration::OtherCopy) => "Use this copy",
            _ => "Add to Open with",
        };
        actions = actions.child(
            action(k, "association-register", label, ButtonVariant::Outline)
                .on_press(|s: &mut State| change_registration(s, true)),
        );
    }
    if matches!(
        panel.registration,
        Ok(Registration::Current | Registration::Partial)
    ) {
        actions = actions.child(
            action(
                k,
                "association-unregister",
                "Remove registration",
                ButtonVariant::Outline,
            )
            .on_press(|s: &mut State| change_registration(s, false)),
        );
    }
    if panel.registration.is_ok() {
        status_card = status_card.child(actions.pt(5.));
    }

    let mut body = col()
        .key("association-body")
        .w_full()
        .gap(14.)
        .child(
            col()
                .gap(6.)
                .w_full()
                .child(
                    text("Markdown files")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                )
                .child(extensions)
                .child(status_card.mt(4.)),
        )
        .child(
            col()
                .key("association-system-section")
                .gap(5.)
                .w_full()
                .pt(12.)
                .border_sides([1., 0., 0., 0.], k.c.border_base)
                .child(
                    text("Default app")
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base),
                )
                .child(
                    text("Choose which app opens Markdown files by default in Windows Settings.")
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .wrap()
                        .w_full(),
                )
                .child(
                    row().pt(3.).child(
                        action(
                            k,
                            "association-defaults",
                            "Open Windows Settings",
                            ButtonVariant::Outline,
                        )
                        .on_press(|s: &mut State| open_default_apps(s)),
                    ),
                ),
        );
    if let Some(note) = &panel.note {
        body = body.child(
            text(note.clone())
                .font(k.ty.small)
                .color(k.c.text_muted)
                .wrap_anywhere()
                .w_full(),
        );
    }
    body.key("settings-file-associations-panel").pt(4.)
}

fn action(k: &Kit, key: &'static str, label: &str, variant: ButtonVariant) -> El {
    Button::new(label)
        .control_size(ControlSize::Regular)
        .variant(variant)
        .build(k)
        .key(key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_tests::{open_associations_from_settings, runtime, settle};

    #[test]
    fn actions_reflect_incomplete_other_copy_and_unavailable_status() {
        let cases = [
            (Ok(Registration::Partial), Some("Repair registration"), true),
            (Ok(Registration::OtherCopy), Some("Use this copy"), false),
            (Err("Registry unavailable".to_owned()), None, false),
        ];
        let mut rt = runtime(&[]);
        open_associations_from_settings(&mut rt);
        for (registration, register_label, can_remove) in cases {
            rt.update(move |s, _| {
                s.association_panel.as_mut().unwrap().registration = registration
            });
            settle(&mut rt);
            let elements = rt.elements();
            let register = elements
                .iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("association-register"));
            assert_eq!(register.and_then(|e| e.label.as_deref()), register_label);
            assert_eq!(rt.find("association-unregister").is_some(), can_remove);
            assert!(rt.find("association-defaults").is_some());
        }
    }
}
