use super::{cancel_draft, preference, save, STATE};
use crate::{ui::{controls::button, settings_layout as form}, workspace::State};
use nomder_core::theme::material::{MaterialChoice, MaterialPlatform, MaterialStatus, EDITOR_MIN, SIDEBAR_MIN};
use rune::{El, Tx, row, text};
use rune_kit::{Kit, Slider};

fn choice_name(choice: MaterialChoice) -> &'static str {
    match choice {
        MaterialChoice::Solid => "Solid",
        MaterialChoice::System => "System",
        MaterialChoice::Mica => "Mica",
        MaterialChoice::MicaAlt => "Mica Alt",
        MaterialChoice::Acrylic => "Acrylic",
        MaterialChoice::Glass => "Glass",
    }
}
fn choice_key(choice: MaterialChoice) -> &'static str {
    match choice {
        MaterialChoice::Solid => "settings-material-solid",
        MaterialChoice::System => "settings-material-system",
        MaterialChoice::Mica => "settings-material-mica",
        MaterialChoice::MicaAlt => "settings-material-mica-alt",
        MaterialChoice::Acrylic => "settings-material-acrylic",
        MaterialChoice::Glass => "settings-material-glass",
    }
}
fn choices(platform: MaterialPlatform) -> &'static [MaterialChoice] {
    use MaterialChoice as C;
    match platform {
        MaterialPlatform::Windows => &[C::Solid,C::System,C::Mica,C::MicaAlt,C::Acrylic],
        MaterialPlatform::MacOs => &[C::Solid,C::System,C::Glass],
        MaterialPlatform::Wayland => &[C::Solid,C::System],
        MaterialPlatform::Other => &[C::Solid],
    }
}
fn set_choice(s: &mut State, choice: MaterialChoice, _: &mut Tx) {
    if !s.settings.is_open() || s.settings.section != crate::ui::settings_route::Section::Appearance { return; }
    if !choices(s.slots.peek(&STATE).platform).contains(&choice) { return; }
    cancel_draft(s);
    let mut p=preference(s);
    p.choice=choice;
    save(s,p);
}
fn opacity(s: &State, k: &Kit, sidebar: bool) -> El {
    let pref=preference(s);
    let (key,label,min,value) = if sidebar { ("settings-sidebar-opacity","Sidebar Opacity",SIDEBAR_MIN,pref.sidebar) }
        else { ("settings-editor-opacity","Editor Opacity",EDITOR_MIN,pref.editor) };
    row().gap(6.).w_full().items_center()
        .child(Slider::new(key,f32::from(value)).range(f32::from(min)..=100.).keyboard_step(1.)
            .label(label).hide_label().value_text(format!("{value}%")).width(145.)
            .disabled(pref.choice==MaterialChoice::Solid || !choices(s.slots.peek(&STATE).platform).contains(&pref.choice))
            .on_change(move |s: &mut State, v, done| apply_opacity(s,sidebar,v,done))
            .on_cancel(cancel_draft).build(k))
        .child(text(format!("{value}%")).key(format!("{key}-value")).font(k.ty.small).w(38.).color(k.c.text_muted))
}
fn apply_opacity(s: &mut State, sidebar: bool, value: f32, done: bool) {
    if !value.is_finite() || !s.settings.is_open()
        || s.settings.section != crate::ui::settings_route::Section::Appearance { return; }
    let mut p=preference(s);
    if p.choice==MaterialChoice::Solid { cancel_draft(s); return; }
    let v=value.round().clamp(0.,100.) as u8;
    if sidebar { p.sidebar=v; } else { p.editor=v; }
    p=p.normalized();
    if done { save(s,p); }
    else {
        s.slots.poll_mut(&STATE).draft=Some(p);
        s.slots.touch(&STATE);
    }
}
fn status_msg(status: MaterialStatus) -> &'static str {
    match status {
        MaterialStatus::Solid => "Solid background",
        MaterialStatus::Unsupported => "Unsupported on this compositor; solid background",
        MaterialStatus::Accessibility => "System accessibility settings require a solid background",
        MaterialStatus::CpuFallback => "Waiting for a supported hardware GPU; solid background",
        MaterialStatus::Unfocused => "Inactive window; solid background",
        MaterialStatus::AwaitingAcceptance => "Native material not yet accepted; solid background",
        MaterialStatus::WholeWindowAccepted => "Native backdrop accepted by the window host",
        MaterialStatus::MacNodeRequested => "System material requested (opaque fallback available)",
    }
}
pub(in crate::ui) fn display_controls(body: El, s: &State, k: &Kit, stacked: bool) -> El {
    let c=s.slots.get(&STATE);
    let p=preference(s);
    let platform_choices=choices(c.platform);
    let mut buttons=row().gap(4.).flex_wrap().w_full();
    for &choice in platform_choices {
        let b=button(choice_key(choice),choice_name(choice),k.dark,move |s,tx|set_choice(s,choice,tx))
            .px(9.).label(choice_name(choice));
        buttons=buttons.child(if p.choice==choice { b.description_static("Selected").border(1.,k.c.border_strong) } else { b });
    }
    let status=c.latest.get().map(|o| {
        format!("{} · Effective sidebar {}%, editor {}%",status_msg(o.plan.status),o.plan.sidebar,o.plan.editor)
    }).unwrap_or_else(||"Solid background".into());
    body.child(form::group(k,"Window material (experimental)"))
        .child(form::field(k,"Background Material",buttons,stacked))
        .child(form::field(k,"Sidebar Opacity",opacity(s,k,true),stacked))
        .child(form::field(k,"Editor Opacity",opacity(s,k,false),stacked))
        .child(text(status).key("settings-material-status").w_full().wrap().font(k.ty.small).color(k.c.text_muted))
        .child(text("Changes to the native host apply after returning to the workspace. Contrast protection may increase opacity; text stays opaque.")
            .w_full().wrap().font(k.ty.small).color(k.c.text_muted))
}
