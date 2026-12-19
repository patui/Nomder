use super::controls::button;
use crate::workspace::State;
use nomder_platform::file_associations::{EXTENSIONS, Registration};
use rune::{
    El, Tx, col, row, text,
    tok::{self, type_},
};
use rune_kit::{Dialog, Kit};

#[derive(Debug)]
pub(crate) struct Panel {
    registration: Result<Registration, String>,
    note: Option<String>,
}

pub(super) fn open(s: &mut State, _: &mut Tx) {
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

pub(super) fn dialog(s: &State, k: &Kit, overlays: &mut Vec<El>) {
    let Some(panel) = &s.association_panel else {
        return;
    };
    let theme = tok::theme(s.dark);
    let muted = theme.text_secondary;
    let can_remove = matches!(
        panel.registration,
        Ok(Registration::Current | Registration::Partial)
    );
    let can_register = !matches!(panel.registration, Ok(Registration::Current) | Err(_));
    let status = match &panel.registration {
        Ok(Registration::Current) => "This copy of Nomder is in Open with.".into(),
        Ok(Registration::Absent) => "Not added to Open with.".into(),
        Ok(Registration::Partial) => {
            "Nomder's registration is incomplete. Add it again to repair it.".into()
        }
        Ok(Registration::OtherCopy) => {
            "Another copy is registered. Adding this copy replaces it.".into()
        }
        Err(err) => format!("Couldn't check file associations: {err}"),
    };
    let choices = EXTENSIONS.join("    ");
    let mut body = col()
        .w_full()
        .gap(10.)
        .child(text(choices).font(type_::LABEL).color(theme.text))
        .child(
            text(status)
                .font(type_::LABEL)
                .color(theme.text)
                .wrap_anywhere(),
        )
        .child(
            row()
                .gap(8.)
                .child(
                    button(
                        "association-register",
                        "Add to Open with",
                        s.dark,
                        |s, _| change_registration(s, true),
                    )
                    .disabled(!can_register),
                )
                .child(
                    button(
                        "association-unregister",
                        "Remove registration",
                        s.dark,
                        |s, _| change_registration(s, false),
                    )
                    .disabled(!can_remove),
                ),
        )
        .child(
            text("Windows controls which app opens each file by default.")
                .font(type_::LABEL)
                .color(muted),
        )
        .child(
            row()
                .items_center()
                .gap(8.)
                .child(button(
                    "association-defaults",
                    "Windows Default apps",
                    s.dark,
                    |s, _| open_default_apps(s),
                ))
                .child(button("association-close", "Done", s.dark, |s, _| {
                    s.association_panel = None
                })),
        );
    if let Some(note) = &panel.note {
        body = body.child(
            text(note.clone())
                .font(type_::LABEL)
                .color(muted)
                .wrap_anywhere(),
        );
    }
    Dialog::new("file-associations", "File associations")
        .description("Manage how Windows opens Markdown files.")
        .width(460.)
        .fit()
        .open(true)
        .on_close(|s: &mut State| s.association_panel = None)
        .child(body)
        .build(k, overlays);
}
