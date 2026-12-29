//! Authoritative keymap table, application command registry, and phased shortcut
//! dispatch (#198).
//!
//! Every static shortcut Nomder binds lives once in [`BINDS`]: its stable id, the
//! registered command it runs, the phase of the key chain that checks it, how the
//! existing handler recognised it, and the `rune::Keybind` each platform uses.
//! Matching, menu shortcut labels, and keycap text all read this table, and an
//! override layer (future Settings › Shortcuts) can replace a row's keys without a
//! second table. [`COMMANDS`] plus the editing commands list every application
//! command with an explicit `order`; [`validate`] rejects duplicate or dangling
//! ids at start-up.
//!
//! Matching keeps each shortcut's existing predicate exactly: `is_command` rows
//! accept the primary modifier with any other modifiers held (so Ctrl+Shift+S still
//! reaches Save As), exact rows use `Keybind::matches_tx`, and the rest keep their
//! literal key/modifier tests.

use std::sync::{LazyLock, RwLock};

use rune::{Key, KeyEvent, KeyPlatform, Keybind, Tx};

/// Dispatch phase: where in the key chain a shortcut is checked. Earlier phases
/// own the keyboard before later ones see the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// The unified modal layer (`handle_modal_key`) owns every key.
    Modal,
    /// Full-window surfaces (Local History, Settings) that close on their own keys
    /// and swallow document shortcuts instead of acting on the hidden document.
    Surface,
    /// Zoom keys checked before the window-wide application shortcuts.
    BeforeApplication,
    /// Window-wide application shortcuts in `app::keyboard`.
    Application,
    /// Focused source-editor formatting shortcuts.
    Editor,
}

impl Phase {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::Modal => "modal",
            Self::Surface => "surface",
            Self::BeforeApplication => "before_application",
            Self::Application => "application",
            Self::Editor => "editor",
        }
    }
}

/// One static shortcut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Bind {
    LinkBack,
    TabCycle,
    Exit,
    OutlineFocus,
    Open,
    Recent,
    QuickOpen,
    Find,
    Replace,
    CloseTab,
    Save,
    SaveAs,
    NewTab,
    Reload,
    Undo,
    Redo,
    FindNext,
    FindPrevious,
    Settings,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Bold,
    Italic,
    AddNextOccurrence,
    AddCaretAbove,
    AddCaretBelow,
}

/// How the existing handler recognised the shortcut. Kept per row so moving a
/// shortcut into the table never changes which key events it accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Match {
    /// `ev.is_command(c)`: primary modifier plus `c`, whatever else is held.
    Command(char),
    /// `ev.is_command('+') || ev.is_command('=')`.
    CommandPlusOrEquals,
    /// Exact chord on this platform, layout aware (`Keybind::matches_tx`).
    Exact,
    /// `Key::Left` with Alt and neither primary nor Shift.
    AltLeft,
    /// `Key::Tab` with Ctrl held (Shift selects the direction).
    CtrlTab,
    /// `Key::Function(n)` (Shift selects the direction).
    Function(u8),
    /// The focused editor's standard edit command character.
    EditCommand(char),
}

pub(crate) struct Binding {
    pub(crate) bind: Bind,
    /// Stable id, also the settings key for a future override.
    pub(crate) id: &'static str,
    /// Registered command this shortcut runs.
    pub(crate) command: &'static str,
    pub(crate) phase: Phase,
    matcher: Match,
    keybind: Keybind,
}

fn row(bind: Bind, id: &'static str, command: &'static str, phase: Phase, matcher: Match, spec: &str) -> Binding {
    Binding { bind, id, command, phase, matcher, keybind: Keybind::new(spec) }
}

static BINDS: LazyLock<Vec<Binding>> = LazyLock::new(|| {
    use Bind::*;
    use Match::*;
    use Phase::{Application, BeforeApplication, Editor, Surface};
    vec![
        row(LinkBack, "link.back", "link.back", Application, AltLeft, "alt+left"),
        row(TabCycle, "tab.cycle", "tab.cycle", Application, CtrlTab, "ctrl+tab, ctrl+shift+tab"),
        row(Exit, "app.exit", "app.exit", Application, Command('q'), "mod+q"),
        row(OutlineFocus, "outline.focus", "outline.focus", Application, Exact, "mod+shift+o"),
        row(Open, "file.open", "file.open", Application, Exact, "mod+o"),
        row(Recent, "recent.show", "recent.show", Application, Command('e'), "mod+e"),
        row(QuickOpen, "file.quickOpen", "file.quickOpen", Application, Exact, "mod+p"),
        row(Find, "find.show", "find.show", Application, Command('f'), "mod+f"),
        row(Replace, "replace.show", "replace.show", Application, Command('h'), "mod+h"),
        row(CloseTab, "tab.close", "tab.close", Application, Command('w'), "mod+w"),
        row(Save, "file.save", "file.save", Application, Command('s'), "mod+s"),
        // Save As shares Save's key event; the handler reads Shift. Listed for its label.
        row(SaveAs, "file.saveAs", "file.saveAs", Application, Command('s'), "mod+shift+s"),
        row(NewTab, "tab.new", "tab.new", Application, Command('n'), "mod+n"),
        row(Reload, "file.reload", "file.reload", Application, Command('r'), "mod+r"),
        row(Undo, "edit.undo", "edit.undo", Application, Command('z'), "mod+z"),
        row(Redo, "edit.redo", "edit.redo", Application, Command('z'), "mod+shift+z"),
        row(FindNext, "find.next", "find.next", Application, Function(3), "f3"),
        row(FindPrevious, "find.previous", "find.previous", Application, Function(3), "shift+f3"),
        row(Settings, "settings.open", "settings.open", Surface, Command(','), "mod+comma"),
        row(ZoomIn, "view.zoomIn", "view.zoomIn", BeforeApplication, CommandPlusOrEquals, "mod+plus, mod+equal"),
        row(ZoomOut, "view.zoomOut", "view.zoomOut", BeforeApplication, Command('-'), "mod+minus"),
        row(ZoomReset, "view.zoomReset", "view.zoomReset", BeforeApplication, Command('0'), "mod+0"),
        row(Bold, "format.bold", "bold", Editor, EditCommand('b'), "mod+b"),
        row(Italic, "format.italic", "italic", Editor, EditCommand('i'), "mod+i"),
        row(AddNextOccurrence, "edit.addNextOccurrence", "edit.addNextOccurrence", Editor, Exact, "mod+d"),
        row(AddCaretAbove, "edit.addCaretAbove", "edit.addCaretAbove", Editor, Exact, "ctrl+alt+up"),
        row(AddCaretBelow, "edit.addCaretBelow", "edit.addCaretBelow", Editor, Exact, "ctrl+alt+down"),
    ]
});

pub(crate) fn bindings() -> &'static [Binding] {
    &BINDS
}

pub(crate) fn binding(bind: Bind) -> &'static Binding {
    BINDS.iter().find(|b| b.bind == bind).expect("every Bind has a table row")
}

/// User overrides keyed by binding id. Empty until Settings › Shortcuts exists;
/// an override replaces only the keys, never the command or phase.
static OVERRIDES: LazyLock<RwLock<Vec<(&'static str, Keybind)>>> = LazyLock::new(Default::default);

fn override_for(id: &str) -> Option<Keybind> {
    OVERRIDES.read().ok()?.iter().find(|(k, _)| *k == id).map(|(_, v)| v.clone())
}

fn matches_default(b: &Binding, ev: &KeyEvent, tx: Option<&Tx>) -> bool {
    match b.matcher {
        Match::Command(c) => ev.is_command(c),
        Match::CommandPlusOrEquals => ev.is_command('+') || ev.is_command('='),
        Match::Exact => match tx {
            Some(tx) => b.keybind.matches_tx(ev, tx),
            None => b.keybind.matches(ev),
        },
        Match::AltLeft => ev.key == Key::Left && ev.mods.alt && !ev.mods.cmd && !ev.mods.shift,
        Match::CtrlTab => ev.key == Key::Tab && ev.mods.ctrl,
        Match::Function(n) => ev.key == Key::Function(n),
        Match::EditCommand(c) => ev.edit_command() == Some(c),
    }
}

/// Whether `ev` triggers `bind`: its override when one is installed, else the
/// shortcut's original predicate.
pub(crate) fn matches(bind: Bind, ev: &KeyEvent, tx: Option<&Tx>) -> bool {
    let b = binding(bind);
    match override_for(b.id) {
        Some(keys) => match tx {
            Some(tx) => keys.matches_tx(ev, tx),
            None => keys.matches(ev),
        },
        None => matches_default(b, ev, tx),
    }
}

fn keybind_of(b: &Binding) -> Keybind {
    override_for(b.id).unwrap_or_else(|| b.keybind.clone())
}

/// Menu shortcut text in Nomder's existing style: "⌘O" / "⌘Shift+S" on macOS,
/// "Ctrl+O" / "Ctrl+Shift+S" elsewhere.
pub(crate) fn menu_label(bind: Bind) -> String {
    menu_label_on(bind, KeyPlatform::current())
}

pub(crate) fn menu_label_on(bind: Bind, platform: KeyPlatform) -> String {
    let keys = keybind_of(binding(bind));
    let Some(chord) = keys.chords_on(platform).first() else { return String::new() };
    if platform != KeyPlatform::Mac {
        return chord.label_on(platform);
    }
    // Apple orders Shift before Command ("⇧⌘S"); Nomder's menus read "⌘Shift+S".
    let caps = chord.keycaps_on(platform);
    let (mods, key) = caps.split_at(caps.len().saturating_sub(1));
    let mut out = String::new();
    for m in mods.iter().filter(|m| m.as_str() != "⇧") {
        out.push_str(m);
    }
    if mods.iter().any(|m| m == "⇧") {
        out.push_str("Shift+");
    }
    out.push_str(key.first().map(String::as_str).unwrap_or(""));
    out
}

/// Outline help text in its existing style: "⌘⇧O" on macOS, "Ctrl+Shift+O" elsewhere.
pub(crate) fn outline_label(bind: Bind) -> String {
    let platform = KeyPlatform::current();
    keybind_of(binding(bind)).chords_on(platform).first().map(|c| c.label_on(platform)).unwrap_or_default()
}

/// Editing command key bound to the focused editor's edit-command character.
pub(crate) fn editor_shortcut_key(ch: char) -> Option<&'static str> {
    bindings().iter().find(|b| b.phase == Phase::Editor && b.matcher == Match::EditCommand(ch)).map(|b| b.command)
}

/// One label per key for drawing keycaps ("Ctrl", "Shift", "S").
#[cfg(test)]
pub(crate) fn keycaps(bind: Bind) -> Vec<String> {
    let platform = KeyPlatform::current();
    keybind_of(binding(bind)).chords_on(platform).first().map(|c| c.keycaps_on(platform)).unwrap_or_default()
}

/// A command title: static text now, optionally a localization key later.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CommandTitle {
    Static(&'static str),
}

impl CommandTitle {
    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Static(text) => text,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    File,
    Tab,
    Edit,
    View,
    Find,
    Format,
    Insert,
    App,
}

impl Section {
    pub(crate) const ALL: [Section; 8] = [
        Self::File, Self::Tab, Self::Edit, Self::View, Self::Find, Self::Format, Self::Insert, Self::App,
    ];
}

#[derive(Clone, Copy)]
pub(crate) struct CommandEntry {
    pub(crate) id: &'static str,
    pub(crate) title: CommandTitle,
    /// Slash-menu label when the command is offered by the slash menu.
    pub(crate) slash: Option<&'static str>,
    pub(crate) bind: Option<Bind>,
    pub(crate) section: Section,
    /// Explicit palette/menu order within the registry.
    pub(crate) order: u16,
}

const fn cmd(id: &'static str, title: &'static str, bind: Option<Bind>, section: Section, order: u16) -> CommandEntry {
    CommandEntry { id, title: CommandTitle::Static(title), slash: None, bind, section, order }
}

/// Workspace and application commands.
pub(crate) static COMMANDS: &[CommandEntry] = &[
    cmd("file.open", "Open…", Some(Bind::Open), Section::File, 10),
    cmd("file.save", "Save", Some(Bind::Save), Section::File, 20),
    cmd("file.saveAs", "Save As…", Some(Bind::SaveAs), Section::File, 30),
    cmd("file.reload", "Reload from Disk", Some(Bind::Reload), Section::File, 40),
    cmd("file.quickOpen", "Go to File…", Some(Bind::QuickOpen), Section::File, 45),
    cmd("recent.show", "Recent Files", Some(Bind::Recent), Section::File, 50),
    cmd("tab.new", "New Tab", Some(Bind::NewTab), Section::Tab, 60),
    cmd("tab.close", "Close Tab", Some(Bind::CloseTab), Section::Tab, 70),
    cmd("tab.cycle", "Next / Previous Tab", Some(Bind::TabCycle), Section::Tab, 80),
    cmd("find.show", "Find…", Some(Bind::Find), Section::Find, 90),
    cmd("replace.show", "Replace", Some(Bind::Replace), Section::Find, 100),
    cmd("find.next", "Find Next", Some(Bind::FindNext), Section::Find, 110),
    cmd("find.previous", "Find Previous", Some(Bind::FindPrevious), Section::Find, 120),
    cmd("edit.undo", "Undo", Some(Bind::Undo), Section::Edit, 130),
    cmd("edit.redo", "Redo", Some(Bind::Redo), Section::Edit, 140),
    cmd("edit.addNextOccurrence", "Add Next Occurrence", Some(Bind::AddNextOccurrence), Section::Edit, 142),
    cmd("edit.addCaretAbove", "Add Caret Above", Some(Bind::AddCaretAbove), Section::Edit, 144),
    cmd("edit.addCaretBelow", "Add Caret Below", Some(Bind::AddCaretBelow), Section::Edit, 146),
    cmd("outline.focus", "Focus Outline Filter", Some(Bind::OutlineFocus), Section::View, 150),
    cmd("outline.toggle", "Toggle Outline", None, Section::View, 160),
    cmd("view.zoomIn", "Zoom In", Some(Bind::ZoomIn), Section::View, 170),
    cmd("view.zoomOut", "Zoom Out", Some(Bind::ZoomOut), Section::View, 180),
    cmd("view.zoomReset", "Reset Zoom", Some(Bind::ZoomReset), Section::View, 190),
    cmd("view.source", "Source Mode", None, Section::View, 200),
    cmd("view.live", "Live Edit Mode", None, Section::View, 210),
    cmd("view.split", "Split Mode", None, Section::View, 220),
    cmd("view.preview", "Preview Mode", None, Section::View, 230),
    cmd("files.toggle", "Show / Hide Files", None, Section::View, 240),
    cmd("link.back", "Back", Some(Bind::LinkBack), Section::View, 250),
    cmd("history.show", "Local History", None, Section::File, 260),
    cmd("settings.open", "Settings…", Some(Bind::Settings), Section::App, 270),
    cmd("app.exit", "Exit", Some(Bind::Exit), Section::App, 280),
];

/// Editing commands, read from the one editor command declaration so slash labels
/// and titles are not duplicated.
pub(crate) fn editor_entries() -> Vec<CommandEntry> {
    use crate::workspace::formatting::editor_commands as editor;
    let specs = editor::HEADINGS.into_iter().chain(editor::ACTIONS).chain([editor::CHECKED_TASK, editor::RULE, editor::LINK, editor::IMAGE]).chain(editor::TEMPLATES);
    specs.enumerate().map(|(i, spec)| {
        let bind = match spec.key {
            "bold" => Some(Bind::Bold),
            "italic" => Some(Bind::Italic),
            _ => None,
        };
        CommandEntry {
            id: spec.key,
            title: CommandTitle::Static(spec.label),
            slash: spec.slash_label,
            bind,
            section: if spec.slash_label.is_some() { Section::Insert } else { Section::Format },
            order: 300 + i as u16,
        }
    }).collect()
}

/// Slash-menu label for an editing command, from the registry.
pub(crate) fn slash_label(id: &str) -> Option<&'static str> {
    editor_entries().into_iter().find(|c| c.id == id).and_then(|c| c.slash)
}

/// Registry entries in explicit `order`.
pub(crate) fn ordered() -> Vec<CommandEntry> {
    let mut all: Vec<CommandEntry> = COMMANDS.iter().copied().chain(editor_entries()).collect();
    all.sort_by_key(|c| c.order);
    all
}

/// Duplicate binding ids, duplicate command ids, and bindings or commands that
/// reference each other inconsistently. Empty when the tables are consistent.
pub(crate) fn validation_errors() -> Vec<String> {
    let mut errors = Vec::new();
    let binds = bindings();
    for (i, b) in binds.iter().enumerate() {
        if binds[..i].iter().any(|o| o.id == b.id || o.bind == b.bind) {
            errors.push(format!("duplicate binding id {}", b.id));
        }
    }
    let commands = ordered();
    for (i, c) in commands.iter().enumerate() {
        if commands[..i].iter().any(|o| o.id == c.id) {
            errors.push(format!("duplicate command id {}", c.id));
        }
        if commands[..i].iter().any(|o| o.order == c.order) {
            errors.push(format!("duplicate command order {}", c.order));
        }
        if c.title.text().is_empty() {
            errors.push(format!("command {} has an empty title", c.id));
        }
        if !Section::ALL.contains(&c.section) {
            errors.push(format!("command {} has an unknown section", c.id));
        }
        if let Some(bind) = c.bind
            && binding(bind).command != c.id
        {
            errors.push(format!("command {} names a binding owned by {}", c.id, binding(bind).command));
        }
    }
    for b in binds {
        if !commands.iter().any(|c| c.id == b.command) {
            errors.push(format!("binding {} targets unregistered command {}", b.id, b.command));
        }
    }
    errors
}

// Compile-time check: a Bind appears at most once in the static id list below,
// which mirrors BINDS one-for-one.
const BIND_LIST: &[Bind] = &[
    Bind::LinkBack, Bind::TabCycle, Bind::Exit, Bind::OutlineFocus, Bind::Open, Bind::Recent,
    Bind::QuickOpen, Bind::Find, Bind::Replace, Bind::CloseTab, Bind::Save, Bind::SaveAs, Bind::NewTab,
    Bind::Reload, Bind::Undo, Bind::Redo, Bind::FindNext, Bind::FindPrevious, Bind::Settings,
    Bind::ZoomIn, Bind::ZoomOut, Bind::ZoomReset, Bind::Bold, Bind::Italic,
    Bind::AddNextOccurrence, Bind::AddCaretAbove, Bind::AddCaretBelow,
];
const _: () = {
    let mut i = 0;
    while i < BIND_LIST.len() {
        let mut j = i + 1;
        while j < BIND_LIST.len() {
            assert!(BIND_LIST[i] as usize != BIND_LIST[j] as usize, "keymap: duplicate Bind");
            j += 1;
        }
        i += 1;
    }
};

/// Start-up validation: logs a bounded, content-free result.
pub(crate) fn validate() {
    let errors = validation_errors();
    let missing_rows = BIND_LIST.iter().filter(|b| !bindings().iter().any(|r| r.bind == **b)).count();
    if errors.is_empty() && missing_rows == 0 {
        crate::app_log::app_log!(crate::app_log::Level::Info, "keymap", "keymap_validated",
            "bindings" => crate::app_log::Value::Count(bindings().len() as u64),
            "commands" => crate::app_log::Value::Count(ordered().len() as u64));
    } else {
        crate::app_log::app_log!(crate::app_log::Level::Warn, "keymap", "keymap_validation_failed",
            "errors" => crate::app_log::Value::Count((errors.len() + missing_rows) as u64));
        debug_assert!(false, "keymap validation failed: {errors:?}");
    }
}

/// Records one shortcut dispatch decision with static ids only.
pub(crate) fn log_dispatch(bind: Bind, phase: Phase, outcome: &'static str) {
    crate::app_log::app_log!(crate::app_log::Level::Info, "keymap", "shortcut_dispatched",
        "binding" => crate::app_log::Value::Code(binding(bind).id),
        "command" => crate::app_log::Value::Code(binding(bind).command),
        "phase" => crate::app_log::Value::Code(phase.code()),
        "outcome" => crate::app_log::Value::Code(outcome));
}

/// Records a phase-level dispatch whose command is identified by a static id.
pub(crate) fn log_dispatch_phase(phase: Phase, command: &'static str, outcome: &'static str) {
    crate::app_log::app_log!(crate::app_log::Level::Info, "keymap", "shortcut_dispatched",
        "command" => crate::app_log::Value::Code(command),
        "phase" => crate::app_log::Value::Code(phase.code()),
        "outcome" => crate::app_log::Value::Code(outcome));
}

/// Records that an earlier phase owned the key, so application shortcuts stayed isolated.
pub(crate) fn log_isolated(phase: Phase, reason: &'static str) {
    crate::app_log::app_log!(crate::app_log::Level::Info, "keymap", "shortcut_isolated",
        "phase" => crate::app_log::Value::Code(phase.code()),
        "reason" => crate::app_log::Value::Code(reason));
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    fn command_event(c: char, shift: bool) -> KeyEvent {
        KeyEvent {
            key: Key::Command(c),
            mods: Mods { ctrl: !cfg!(target_os = "macos"), cmd: true, shift, ..Default::default() },
        }
    }

    #[test]
    fn tables_are_consistent_and_binds_unique() {
        assert_eq!(validation_errors(), Vec::<String>::new());
        assert_eq!(bindings().len(), BIND_LIST.len());
        for b in BIND_LIST {
            assert_eq!(bindings().iter().filter(|r| r.bind == *b).count(), 1);
        }
        assert_eq!(editor_entries().len(), 23);
        let slash: Vec<_> = ordered().into_iter().filter_map(|c| c.slash.map(|s| (c.id, s))).collect();
        assert_eq!(slash.len(), 5);
        assert_eq!(slash_label("rule"), Some("Horizontal rule"));
        assert!(ordered().windows(2).all(|w| w[0].order < w[1].order));
        assert!(ordered().iter().all(|c| !c.title.text().is_empty()));
        let _ = keycaps(Bind::SaveAs);
        let _ = (Section::File, Section::Tab, Section::Edit, Section::View, Section::Find, Section::Format, Section::Insert, Section::App);
    }

    #[test]
    fn command_rows_keep_is_command_semantics_and_exact_rows_do_not() {
        assert!(matches(Bind::Save, &command_event('s', true), None));
        assert!(matches(Bind::Save, &command_event('s', false), None));
        assert!(!matches(Bind::Save, &command_event('x', false), None));
        let mut alt_o = command_event('o', false);
        alt_o.mods.alt = true;
        // mod+o for Open is an exact chord: Alt held does not open.
        assert!(!matches(Bind::Open, &alt_o, None));
        assert!(matches(Bind::Open, &command_event('o', false), None));
        assert!(!matches(Bind::Open, &command_event('o', true), None));
        assert!(matches(Bind::OutlineFocus, &command_event('o', true), None));
        assert_eq!(editor_shortcut_key('b'), Some("bold"));
        assert_eq!(editor_shortcut_key('i'), Some("italic"));
        assert_eq!(editor_shortcut_key('x'), None);
    }

    #[test]
    fn menu_labels_keep_existing_text() {
        assert_eq!(menu_label_on(Bind::Open, KeyPlatform::Mac), "⌘O");
        assert_eq!(menu_label_on(Bind::SaveAs, KeyPlatform::Mac), "⌘Shift+S");
        assert_eq!(menu_label_on(Bind::Settings, KeyPlatform::Mac), "⌘,");
        assert_eq!(menu_label_on(Bind::Open, KeyPlatform::Windows), "Ctrl+O");
        assert_eq!(menu_label_on(Bind::SaveAs, KeyPlatform::Linux), "Ctrl+Shift+S");
        assert_eq!(menu_label_on(Bind::Settings, KeyPlatform::Linux), "Ctrl+,");
    }

    /// Headless dispatch through the real app keyboard: success, refused, and
    /// modal-isolation decisions are logged with static ids only.
    #[test]
    fn dispatch_logs_success_refused_and_modal_isolation_without_payloads() {
        use crate::workspace::State;
        let dir = std::env::temp_dir().join(format!("nomder-keymap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("PRIVATE198_keymap.md");
        std::fs::write(&path, "# PRIVATE198 heading\n\nbody\n").unwrap();
        let mut rt = crate::app::build()
            .with_state(State::default())
            .headless_runtime((957., 522.), rune::Env::new(false, 1.0));
        rt.update(|s, _| s.open(&[path.clone()]));
        for _ in 0..20 { rt.frame(1.0 / 60.0); }
        let cmd = |c: char| KeyEvent {
            key: Key::Command(c),
            mods: rune::Mods { ctrl: !cfg!(target_os = "macos"), cmd: true, ..Default::default() },
        };
        let start = crate::app_log::captured().len();
        rt.key(cmd('e'));
        for _ in 0..20 { rt.frame(1.0 / 60.0); }
        assert!(rt.state.menu.is_recent());
        rt.key(cmd('e'));
        for _ in 0..20 { rt.frame(1.0 / 60.0); }

        // Alt+Left with no link history is refused and not consumed.
        rt.key(KeyEvent { key: Key::Left, mods: rune::Mods { alt: true, ..Default::default() } });
        for _ in 0..20 { rt.frame(1.0 / 60.0); }

        // A modal owns the keyboard: Ctrl+F must not reach Find.
        rt.update(|s, tx| s.open_diagram_viewer("graph TD; A-->B".into(), "diagram".into(), tx));
        for _ in 0..20 { rt.frame(1.0 / 60.0); }
        rt.key(cmd('f'));
        for _ in 0..20 { rt.frame(1.0 / 60.0); }
        assert!(!rt.state.find_open, "Ctrl+F must not open Find behind a modal");

        let logs: Vec<String> = crate::app_log::captured()[start..].iter().filter(|l| l.contains("\"target\":\"keymap\"")).cloned().collect();
        let has = |parts: &[&str]| logs.iter().any(|l| parts.iter().all(|p| l.contains(p)));
        assert!(has(&["shortcut_dispatched", "\"binding\":\"recent.show\"", "\"outcome\":\"success\""]), "{logs:?}");
        assert!(has(&["shortcut_dispatched", "\"binding\":\"link.back\"", "\"outcome\":\"refused_no_link_history\""]), "{logs:?}");
        assert!(has(&["shortcut_isolated", "\"phase\":\"modal\"", "\"reason\":\"modal_owns_keyboard\""]), "{logs:?}");
        assert!(logs.iter().all(|l| !l.contains("PRIVATE198")), "private text logged: {logs:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
