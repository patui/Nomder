use super::*;
use crate::workspace::Mode;
use crate::menu_tests::{Fixture, more};
use rune::{Env, Runtime};

fn configured(rt: &mut Runtime<State>, platform: MaterialPlatform, pref: MaterialPreference, store: Option<std::path::PathBuf>) {
    rt.update(|s, _| {
        let c=s.slots.poll_mut(&STATE);
        *c=Coordinator { platform,
            store: store.map(MaterialStore::load).unwrap_or_default(), ..Coordinator::default() };
        c.store.apply(pref).unwrap();
        s.slots.touch(&STATE);
    });
    rt.frame(0.);
}
fn runtime(paths: &[std::path::PathBuf]) -> Runtime<State> {
    let mut rt=crate::app::build().with_state(State::default()).headless_runtime((1200.,1000.),Env::new(false,1.));
    rt.update(|s,_|s.open(paths)); rt.frame(0.); rt
}
fn settle(rt: &mut Runtime<State>) { for _ in 0..80 { rt.frame(1./60.); } }
fn node(rt: &Runtime<State>, key: &str) -> rune::ElementInfo {
    rt.elements().into_iter().find(|e| e.key.as_deref()==Some(key)&&!e.exiting)
        .unwrap_or_else(||panic!("missing {key}"))
}
fn document(rt: &Runtime<State>) -> (u64,String) {
    let d=rt.state.active_doc().unwrap(); (d.id,d.editor().text.clone())
}
fn assert_alpha(rt: &Runtime<State>, key:&str, less_than_one:bool) {
    let n=node(rt,key);
    assert_eq!(n.fill.a < 0.999,less_than_one,"{key} alpha {}",n.fill.a);
    assert_eq!(n.opacity,1.,"{key} group opacity");
}

#[test]
fn ordinary_settings_offer_solid_without_environment_gate_and_preserve_default_workspace() {
    let mut rt=runtime(&[]);
    let before=document(&rt);
    assert_eq!(rt.state.slots.peek(&STATE).store.current(),MaterialPreference::default());
    assert_eq!(rt.state.slots.peek(&STATE).latest.get(),None);
    assert_alpha(&rt,"workspace-top-bar",false);
    more(&mut rt,"settings");
    assert!(rt.find("settings-material-solid").is_some());
    assert_eq!(rt.state.slots.peek(&STATE).last_request,NativeMaterial::None);
    rt.click("settings-back"); settle(&mut rt);
    assert_eq!(document(&rt),before);
    assert_alpha(&rt,"workspace-top-bar",false);
    assert_eq!(rt.state.slots.peek(&STATE).latest.get(),None);
}

#[test]
fn settings_choices_persist_and_sidebar_editor_values_are_independent() {
    let f=Fixture::new();
    let path=f.0.join("window-material-v1");
    let mut rt=runtime(&[]);
    configured(&mut rt,MaterialPlatform::Windows,MaterialPreference::default(),Some(path.clone()));
    let before=document(&rt);
    more(&mut rt,"settings");
    assert!(rt.find("settings-material-acrylic").is_some());
    rt.click("settings-material-acrylic"); settle(&mut rt);
    assert_eq!(MaterialStore::load(path.clone()).current().choice,MaterialChoice::Acrylic);
    // Access a real slider through keyboard focus; one keyboard step is a
    // completed change and saves only that setting.
    rt.update(|_,tx|tx.focus("settings-sidebar-opacity",true));
    rt.key(rune::KeyEvent::from(rune::Key::Right)); settle(&mut rt);
    let p=MaterialStore::load(path.clone()).current();
    assert_eq!(p.sidebar,71);
    assert_eq!(p.editor,90);
    rt.update(|_,tx|tx.focus("settings-editor-opacity",true));
    rt.key(rune::KeyEvent::from(rune::Key::Right)); settle(&mut rt);
    let p=MaterialStore::load(path.clone()).current();
    assert_eq!((p.sidebar,p.editor),(71,91));
    // No host request while settings owns focus; when back, unaccepted
    // background stays opaque rather than drawing a transparent hole.
    assert_eq!(rt.state.slots.peek(&STATE).last_request,NativeMaterial::None);
    rt.click("settings-back"); settle(&mut rt);
    assert_eq!(document(&rt),before);
    assert_alpha(&rt,"workspace-top-bar",false);
    more(&mut rt,"settings");rt.click("settings-material-solid");settle(&mut rt);
    assert_eq!(MaterialStore::load(path).current().choice,MaterialChoice::Solid);
}

#[test]
fn persisted_material_restores_in_fresh_runtime_and_solid_reset_stops_requests() {
    let f=Fixture::new();
    let path=f.0.join("window-material-v1");
    let mut earlier=MaterialStore::load(path.clone());
    let pref=MaterialPreference {choice:MaterialChoice::Acrylic,sidebar:75,editor:92};
    earlier.apply(pref).unwrap();
    // Fresh runtime: load the persisted user choice, not a launch environment flag.
    let mut rt=runtime(&[]);
    rt.update(|s,_| {
        let c=s.slots.poll_mut(&STATE);
        c.platform=MaterialPlatform::Windows;
        c.store=MaterialStore::load(path.clone());
        s.slots.touch(&STATE);
    });
    settle(&mut rt);
    assert_eq!(rt.state.slots.peek(&STATE).store.current(),pref);
    assert_alpha(&rt,"workspace-top-bar",false);
    let before=document(&rt);
    more(&mut rt,"settings");
    assert!(rt.find("settings-material-acrylic").is_some());
    assert_eq!(preference(&rt.state),pref);
    rt.click("settings-material-solid");
    settle(&mut rt);
    rt.click("settings-back");
    settle(&mut rt);
    assert_eq!(MaterialStore::load(path).current().choice,MaterialChoice::Solid);
    assert_eq!(rt.state.slots.peek(&STATE).last_request,NativeMaterial::None);
    assert_alpha(&rt,"workspace-top-bar",false);
    assert_eq!(document(&rt),before);
}

#[test]
fn committed_material_never_changes_document_and_unaccepted_real_view_is_solid() {
    let f=Fixture::new(); let p=f.file("material.md","# Heading\n\nA **bold** sentence.\n\n| A | B |\n|---|---|\n| 1 | 2 |\n");
    let mut rt=runtime(&[p.clone()]);
    let before=document(&rt);
    configured(&mut rt,MaterialPlatform::Windows,MaterialPreference {choice:MaterialChoice::Acrylic,..MaterialPreference::default()},None);
    for (mode,key) in [(Mode::Editor,"mode-editor"),(Mode::Live,"mode-live"),(Mode::Split,"mode-split"),(Mode::Preview,"mode-preview")] {
        rt.click(key); settle(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().mode,mode);
        assert_eq!(document(&rt),before);
        assert_alpha(&rt,"workspace-top-bar",false);
        match mode {
            Mode::Editor => assert_alpha(&rt,&format!("editor-scroll-{}",before.0),false),
            Mode::Live => assert_alpha(&rt,"live-viewport",false),
            Mode::Split => {
                assert_alpha(&rt,&format!("editor-scroll-{}",before.0),false);
                assert_alpha(&rt,&format!("scroll-{}",before.0),false);
            }
            Mode::Preview => assert_alpha(&rt,&format!("scroll-{}",before.0),false),
        }
    }
    assert_eq!(std::fs::read_to_string(p).unwrap(),before.1);
}

#[test]
fn injected_hardware_host_acceptance_tints_all_modes_and_falls_back_on_policy() {
    // Simulation only: no physical DWM/Wayland/Metal claims.
    let f=Fixture::new(); let path=f.file("material.md","# Heading\n\nText stays opaque.\n");
    let mut rt=runtime(&[path]);
    let before=document(&rt);
    configured(&mut rt,MaterialPlatform::Windows,MaterialPreference {choice:MaterialChoice::Acrylic,..MaterialPreference::default()},None);
    rt.window_focus(true);
    rt.set_render_tier(Some(RenderTier::HardwareGpu));
    rt.set_renderer_kind(RendererKind::Gpu);
    rt.set_transparent(true);
    rt.set_window_backdrop(WindowBackdrop::Acrylic);
    settle(&mut rt);
    for (mode,key) in [(Mode::Editor,"mode-editor"),(Mode::Live,"mode-live"),(Mode::Split,"mode-split"),(Mode::Preview,"mode-preview")] {
        rt.click(key);settle(&mut rt);
        assert_eq!(rt.state.active_doc().unwrap().mode,mode);
        assert_eq!(document(&rt),before);
        assert_alpha(&rt,"workspace-top-bar",true);
        assert_eq!(node(&rt,"workspace-content").fill.a,0., "no opaque intermediate document layer");
        match mode {
            Mode::Editor => assert_alpha(&rt,&format!("editor-scroll-{}",before.0),true),
            Mode::Live => assert_alpha(&rt,"live-viewport",true),
            Mode::Split => {
                assert_alpha(&rt,&format!("editor-scroll-{}",before.0),true);
                assert_alpha(&rt,&format!("scroll-{}",before.0),true);
            }
            Mode::Preview => assert_alpha(&rt,&format!("scroll-{}",before.0),true),
        }
    }
    rt.set_system_reduced_transparency(true);rt.frame(1./60.);
    assert_alpha(&rt,"workspace-top-bar",false);
    assert_alpha(&rt,&format!("scroll-{}",before.0),false);
    assert_eq!(document(&rt),before);
}

#[test]
fn github_background_rgb_is_preserved_and_accessibility_restores_solid() {
    use nomder_core::preview_style::Style;
    use nomder_core::theme::{AppearancePreference, ContrastPreference, ThemeId, ThemePreference};
    let f=Fixture::new(); let path=f.file("theme.md","# Heading\n\n[Link](https://example.invalid) and **bold**.\n");
    let mut rt=runtime(&[path.clone()]);
    let before=document(&rt);
    rt.update(|s,tx| {
        s.preview_style.choose(Style::GitHub).unwrap();
        s.request_mode(Mode::Preview,tx);
    });
    configured(&mut rt,MaterialPlatform::Windows,MaterialPreference {choice:MaterialChoice::Acrylic,..MaterialPreference::default()},None);
    rt.window_focus(true);
    rt.set_render_tier(Some(RenderTier::HardwareGpu));
    rt.set_renderer_kind(RendererKind::Gpu);
    rt.set_transparent(true);
    rt.set_window_backdrop(WindowBackdrop::Acrylic);
    let key=format!("scroll-{}",before.0);
    for appearance in [AppearancePreference::Light, AppearancePreference::Dark] {
        rt.update(|s,_|s.apply_theme(ThemePreference {theme: ThemeId::Neutral,appearance,contrast:ContrastPreference::Standard}));
        settle(&mut rt);
        let tinted=node(&rt,&key).fill;
        assert!(tinted.a < 1. || rt.state.slots.peek(&STATE).latest.get().unwrap().plan.editor==100);
        rt.set_system_reduced_transparency(true);rt.frame(1./60.);
        let solid=node(&rt,&key).fill;
        assert_eq!(solid.a,1.);
        assert_eq!((solid.r,solid.g,solid.b),(tinted.r,tinted.g,tinted.b));
        rt.set_system_reduced_transparency(false); settle(&mut rt);
    }
    assert_eq!(document(&rt),before);
    assert_eq!(std::fs::read_to_string(path).unwrap(),before.1);
}

#[test]
fn failed_persist_keeps_previous_preference_and_solid_workspace() {
    let f=Fixture::new(); let path=f.0.join("blocked-material");
    std::fs::create_dir(&path).unwrap();
    let mut rt=runtime(&[]);
    configured(&mut rt,MaterialPlatform::Windows,MaterialPreference::default(),Some(path));
    let before=document(&rt);
    more(&mut rt,"settings");
    rt.click("settings-material-acrylic"); settle(&mut rt);
    assert_eq!(rt.state.slots.peek(&STATE).store.current(), MaterialPreference::default());
    assert!(rt.state.status.contains("Could not save background material"));
    rt.click("settings-back"); settle(&mut rt);
    assert_alpha(&rt,"workspace-top-bar",false);
    assert_eq!(document(&rt),before);
}

// The original master windowed Find fixture assumes synchronous completion
// (#302). The material experiment must preserve asynchronous queued navigation
// with or without an accepted native backdrop. Wait on observed behavior,
// not virtual animation frames or a guessed sleep.
#[test]
fn windowed_github_find_navigates_on_opaque_and_injected_material_hosts() {
    use crate::menu_tests::key;
    use nomder_core::preview_style::Style;
    let f=Fixture::new();
    let paragraph="A readable paragraph with 中文 words. ".repeat(16);
    let mut md=String::new();
    for i in 0..230 {
        md.push_str(&format!("## Section {i}\n\n{paragraph}\n\n"));
    }
    md.push_str("## ExactMaterialFindMarker\n\nTail.\n");
    let visible=|rt:&Runtime<State>| {
        let nodes=rt.elements();
        let Some(d)=rt.state.active_doc() else { return false; };
        let viewport=format!("scroll-{}",d.id);
        let heading=format!("heading-{}-230",d.id);
        let Some(v)=nodes.iter().find(|e| e.key.as_deref()==Some(&viewport) && !e.exiting) else {return false;};
        let Some(w)=nodes.iter().find(|e| e.key.as_deref()==Some(&heading) && !e.exiting) else {return false;};
        let prefix=format!("{}/",w.path);
        nodes.iter().any(|e| !e.exiting && e.role=="heading"
            && (e.path==w.path || e.path.starts_with(&prefix))
            && e.rect[1]>=v.rect[1]-1.
            && e.rect[1]+e.rect[3]<=v.rect[1]+v.rect[3]+1.)
    };
    for material in [false,true] {
        let path=f.file(if material {"tinted.md"} else {"solid.md"},&md);
        let mut rt=runtime(&[path.clone()]);
        rt.update(|s,tx| {
            s.preview_style.choose(Style::GitHub).unwrap();
            s.request_mode(Mode::Preview,tx);
        });
        if material {
            configured(&mut rt,MaterialPlatform::Windows,MaterialPreference{choice:MaterialChoice::Acrylic,..MaterialPreference::default()},None);
            rt.window_focus(true);
            rt.set_render_tier(Some(RenderTier::HardwareGpu));
            rt.set_renderer_kind(RendererKind::Gpu);
            rt.set_transparent(true);
            rt.set_window_backdrop(WindowBackdrop::Acrylic);
        }
        settle(&mut rt);
        let before=document(&rt);
        assert!(!visible(&rt),"marker must start offscreen");
        more(&mut rt,"show-find");
        key(&mut rt,rune::Key::Text("ExactMaterialFindMarker".into()));
        key(&mut rt,rune::Key::Function(3));
        let viewport=format!("scroll-{}",before.0);
        let deadline=std::time::Instant::now()+std::time::Duration::from_secs(12);
        loop {
            rt.frame(1./60.);
            let count=rt.elements().iter().find(|e| e.key.as_deref()==Some("find-count")).and_then(|e|e.text.clone()).unwrap_or_default();
            let offset=rt.scroll_offset_f64(&viewport).unwrap().1;
            if count=="1" && offset>100. && visible(&rt) { break; }
            assert!(std::time::Instant::now()<deadline,"material={material}, count={count}, offset={offset}");
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        assert_eq!(rt.state.search_index,Some(0));
        assert_eq!(document(&rt),before);
        assert_eq!(std::fs::read_to_string(path).unwrap(),before.1);
        assert_alpha(&rt,&viewport,material);
    }
}
