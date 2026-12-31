use super::*;
use crate::theme::{ThemeId, generated};

fn temp(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("nomder-material-{name}-{}-{}",
        std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir(&path).unwrap();
    path
}
#[test]
fn default_is_solid_with_distinct_opt_in_percentages() {
    let p = MaterialPreference::default();
    assert_eq!(p.choice, MaterialChoice::Solid);
    assert_eq!((p.sidebar, p.editor), (70,90));
    for c in MaterialChoice::ALL {
        let p = MaterialPreference { choice: c, sidebar: 68, editor: 94 };
        assert_eq!(decode(encode(p).as_bytes()), Some(p));
    }
}
#[test]
fn invalid_wire_or_missing_file_defaults_to_solid() {
    let path = temp("invalid");
    let file = path.join(NAME);
    assert_eq!(MaterialStore::load(file.clone()).current(), MaterialPreference::default());
    for raw in [
        b"nomder-window-material-v2\nmaterial=system\nsidebar=70\neditor=90\n".as_slice(),
        b"nomder-window-material-v1\nmaterial=unknown\nsidebar=70\neditor=90\n",
        b"nomder-window-material-v1\nmaterial=system\nsidebar=59\neditor=90\n",
        b"nomder-window-material-v1\nmaterial=system\nsidebar=70\neditor=84\n",
        b"nomder-window-material-v1\nmaterial=system\nsidebar=101\neditor=90\n",
        b"nomder-window-material-v1\nmaterial=system\nsidebar=70\n",
        b"nomder-window-material-v1\nmaterial=system\nsidebar=70\neditor=90\neditor=100\n",
        b"\xff\xfe"
    ] {
        assert_eq!(decode(raw), None);
        fs::write(&file, raw).unwrap();
        assert_eq!(MaterialStore::load(file.clone()).current().choice, MaterialChoice::Solid);
    }
    fs::write(&file, vec![b' '; MAX_BYTES+1]).unwrap();
    assert_eq!(MaterialStore::load(file.clone()).current().choice, MaterialChoice::Solid);
    fs::remove_dir_all(path).unwrap();
}
#[test]
fn atomic_save_clamps_and_does_not_write_other_domains() {
    let path = temp("save");
    let file = path.join(NAME);
    let unrelated = path.join("theme-v1");
    fs::write(&unrelated, b"sentinel").unwrap();
    let mut store = MaterialStore::load(file.clone());
    let p = MaterialPreference { choice: MaterialChoice::Acrylic, sidebar: 0, editor: 255 };
    assert_eq!(store.apply(p), Ok(MaterialPersist::Saved));
    assert_eq!(store.revision(), 1);
    let normalized = p.normalized();
    assert_eq!(store.current(), normalized);
    assert_eq!(MaterialStore::load(file.clone()).current(), normalized);
    assert_eq!(fs::read(&unrelated).unwrap(), b"sentinel");
    assert_eq!(store.apply(p), Ok(MaterialPersist::Unchanged));
    assert_eq!(store.revision(), 1);
    assert_eq!(store.apply(MaterialPreference::default()), Ok(MaterialPersist::Saved));
    assert_eq!(MaterialStore::load(file).current(), MaterialPreference::default());
    fs::remove_dir_all(path).unwrap();
}
#[test]
fn write_failure_does_not_publish_and_memory_only_is_explicit() {
    let path = temp("failure");
    let file = path.join(NAME);
    fs::create_dir(&file).unwrap(); // destination is a directory
    let mut store = MaterialStore::load(file);
    let p = MaterialPreference { choice: MaterialChoice::System, ..MaterialPreference::default() };
    assert_eq!(store.apply(p), Err(MaterialWriteFailed));
    assert_eq!(store.current(), MaterialPreference::default());
    assert_eq!(store.revision(), 0);
    let mut memory = MaterialStore::default();
    assert_eq!(memory.apply(p), Ok(MaterialPersist::InMemory));
    assert_eq!(memory.current(), p);
    fs::remove_dir_all(path).unwrap();
}
fn host(platform: MaterialPlatform, state: HostMaterialState) -> HostMaterialFacts {
    HostMaterialFacts { platform, gpu: true, reduced_transparency: false, high_contrast: false, foreground: true, state }
}
fn pref(choice: MaterialChoice) -> MaterialPreference {
    MaterialPreference { choice, ..MaterialPreference::default() }
}
fn opaque(plan: MaterialPlan) {
    assert_eq!((plan.sidebar, plan.editor), (100,100));
}
#[test]
fn platform_selection_matrix_does_not_substitute_unrequested_materials() {
    use MaterialChoice as C; use MaterialPlatform as P; use NativeMaterial as N;
    assert_eq!(C::System.target(P::Windows), N::Mica);
    assert_eq!(C::System.target(P::MacOs), N::MacGlass);
    assert_eq!(C::System.target(P::Wayland), N::WaylandBlur);
    for choice in C::ALL { assert_eq!(choice.target(P::Other), N::None); }
    for choice in [C::Mica,C::MicaAlt,C::Acrylic] {
        assert_eq!(choice.target(P::MacOs), N::None);
        assert_eq!(choice.target(P::Wayland), N::None);
    }
    assert_eq!(C::Glass.target(P::Windows), N::None);
}
#[test]
fn stale_acceptance_and_policy_constraints_keep_background_opaque() {
    use MaterialChoice as C; use MaterialPlatform as P; use NativeMaterial as N; use MaterialStatus as S;
    let mut h = host(P::Windows, HostMaterialState::Accepted(N::Mica));
    let p = pref(C::Acrylic);
    let m = MaterialPlan::resolve(p, h);
    assert_eq!((m.status,m.target),(S::AwaitingAcceptance,N::Acrylic)); opaque(m);
    h.state=HostMaterialState::Accepted(N::Acrylic);
    let m=MaterialPlan::resolve(p,h);
    assert_eq!((m.status,m.sidebar,m.editor),(S::WholeWindowAccepted,70,90));
    h.foreground=false;
    let m=MaterialPlan::resolve(p,h); assert_eq!(m.status,S::Unfocused); opaque(m);
    assert_eq!(m.target,N::Acrylic);
    h.foreground=true; h.high_contrast=true;
    let m=MaterialPlan::resolve(p,h); assert_eq!((m.status,m.target),(S::Accessibility,N::None)); opaque(m);
    h.high_contrast=false; h.reduced_transparency=true;
    let m=MaterialPlan::resolve(p,h); assert_eq!(m.status,S::Accessibility); opaque(m);
    h.reduced_transparency=false; h.gpu=false;
    let m=MaterialPlan::resolve(p,h); assert_eq!(m.status,S::CpuFallback); opaque(m);
    let m=MaterialPlan::resolve(pref(C::Solid),h); assert_eq!(m.status,S::Solid); opaque(m);
}
#[test]
fn mac_node_is_distinct_from_dwm_acceptance_and_wayland_not_focus_gated() {
    use MaterialChoice as C; use MaterialPlatform as P; use NativeMaterial as N; use MaterialStatus as S;
    let p=pref(C::System);
    let h=host(P::MacOs,HostMaterialState::Accepted(N::MacGlass));
    opaque(MaterialPlan::resolve(p,h));
    let h=host(P::MacOs,HostMaterialState::MacNodeRequested);
    let m=MaterialPlan::resolve(p,h); assert_eq!((m.status,m.sidebar,m.editor),(S::MacNodeRequested,70,90));
    let mut h=host(P::Wayland,HostMaterialState::Accepted(N::WaylandBlur)); h.foreground=false;
    assert_eq!(MaterialPlan::resolve(p,h).status,S::WholeWindowAccepted);
}
#[test]
fn contrast_handles_unknown_luminance_and_impossible_pairs() {
    let black=Rgb::new(0,0,0); let white=Rgb::new(255,255,255);
    let mid=Rgb::new(120,120,120);
    assert_eq!(contrast_safe_opacity(white,&[(white,4.5)],85),None);
    assert_eq!(contrast_safe_opacity(white,&[(black,4.5)],100),Some(100));
    assert!(contrast_safe_opacity(black,&[(white,4.5)],60).unwrap()>60);
    assert_eq!(contrast_safe_opacity(mid,&[(mid,4.5)],0),None);
    assert!(contrast_safe_opacity(white,&[(black,f64::NAN)],99).is_none());
}
#[test]
fn all_standard_theme_primary_secondary_muted_colors_have_a_safe_floor() {
    for id in ThemeId::ALL { for dark in [false,true] {
        let t=generated::lookup(id,dark,false);
        let text=[(t.text_primary,4.5),(t.text_secondary,4.5),(t.text_muted,4.5)];
        let s=contrast_safe_opacity(t.surface,&text,SIDEBAR_DEFAULT).unwrap();
        let e=contrast_safe_opacity(t.canvas,&text,EDITOR_DEFAULT).unwrap();
        assert!((SIDEBAR_DEFAULT..=100).contains(&s));
        assert!((EDITOR_DEFAULT..=100).contains(&e));
    }}
}
