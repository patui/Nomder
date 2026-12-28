//! One declaration and guarded dispatch point for native editor commands.
//! Presentation metadata is independent of Rune elements; the existing
//! bounded source planners and transaction owners remain authoritative.
use super::{State, Target, slash::Slot};
use nomder_core::formatting::{self, Action, insert::{self, Kind, BlockTemplate}};
use rune::Tx;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Glyph {
    Bold, Italic, Strike, Code, Bullet, Number, Task, CheckedTask, Quote, Heading,
    Rule, Link, Image, CodeBlock, Table, Math, Mermaid,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Command { Format(Action), Reference(Kind), Rule, Template(BlockTemplate) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spec {
    pub(crate) key: &'static str,
    pub(crate) caption: &'static str,
    pub(crate) label: &'static str,
    pub(crate) glyph: Glyph,
    pub(crate) menu_key: &'static str,
    pub(crate) menu_label: &'static str,
    pub(crate) menu_keeps_open: bool,
    pub(crate) slash_label: Option<&'static str>,
    shortcut: Option<char>,
    command: Command,
}

impl Spec {
    pub(crate) fn cell_inline_action(self)->Option<Action>{
        match self.command {
            Command::Format(a @ (Action::Bold|Action::Italic|Action::Strike|Action::Code))=>Some(a),
            _=>None,
        }
    }
    const fn new(key: &'static str, caption: &'static str, label: &'static str,
                 glyph: Glyph, command: Command) -> Self {
        Self { key, caption, label, glyph, menu_key: key, menu_label: label,
            menu_keeps_open: false, slash_label: None, shortcut: None, command }
    }
    const fn menu(mut self, key: &'static str, label: &'static str) -> Self {
        self.menu_key = key; self.menu_label = label; self.menu_keeps_open = true; self
    }
    const fn slash(mut self, label: &'static str) -> Self { self.slash_label = Some(label); self }
    const fn keybind(mut self, ch: char) -> Self { self.shortcut = Some(ch); self }
}

const fn f(key: &'static str, caption: &'static str, label: &'static str, glyph: Glyph, a: Action) -> Spec {
    Spec::new(key, caption, label, glyph, Command::Format(a))
}
const fn template(key: &'static str, label: &'static str, glyph: Glyph, kind: BlockTemplate) -> Spec {
    Spec::new(key, label, label, glyph, Command::Template(kind))
}

const H1: Spec = f("h1", "Heading 1", "Heading 1", Glyph::Heading, Action::Heading(1)).slash("Heading 1");
const H2: Spec = f("h2", "Heading 2", "Heading 2", Glyph::Heading, Action::Heading(2)).slash("Heading 2");
pub(crate) const HEADINGS: [Spec; 7] = [
    f("paragraph", "Paragraph", "Paragraph", Glyph::Heading, Action::Heading(0)), H1, H2,
    f("h3", "Heading 3", "Heading 3", Glyph::Heading, Action::Heading(3)),
    f("h4", "Heading 4", "Heading 4", Glyph::Heading, Action::Heading(4)),
    f("h5", "Heading 5", "Heading 5", Glyph::Heading, Action::Heading(5)),
    f("h6", "Heading 6", "Heading 6", Glyph::Heading, Action::Heading(6)),
];
pub(crate) const ACTIONS: [Spec; 8] = [
    f("bold", "B", "Bold", Glyph::Bold, Action::Bold).keybind('b'),
    f("italic", "I", "Italic", Glyph::Italic, Action::Italic).keybind('i'),
    f("strike", "S", "Strikethrough", Glyph::Strike, Action::Strike),
    f("quote", "Quote", "Quote", Glyph::Quote, Action::Quote),
    f("bullet", "List", "Bulleted list", Glyph::Bullet, Action::Bullet),
    f("number", "Number", "Numbered list", Glyph::Number, Action::Number),
    f("task", "Task", "Task", Glyph::Task, Action::Task),
    f("code", "Code", "Inline code", Glyph::Code, Action::Code),
];
pub(crate) const CHECKED_TASK: Spec = f("checked-task", "Checked task", "Checked task", Glyph::CheckedTask, Action::TaskChecked);
pub(crate) const RULE: Spec = Spec::new("rule", "Rule", "Insert horizontal rule", Glyph::Rule, Command::Rule)
    .menu("insert-rule", "Insert horizontal rule").slash("Horizontal rule");
pub(crate) const LINK: Spec = Spec::new("link", "Insert link", "Insert link", Glyph::Link, Command::Reference(Kind::Link))
    .menu("insert-link", "Insert link…").slash("Link…");
pub(crate) const IMAGE: Spec = Spec::new("image", "Insert image", "Insert image", Glyph::Image, Command::Reference(Kind::Image))
    .menu("insert-image", "Insert image…").slash("Image…");
pub(crate) const TEMPLATES: [Spec; 4] = [
    template("code-block", "Insert code block", Glyph::CodeBlock, BlockTemplate::Code),
    template("table", "Insert table", Glyph::Table, BlockTemplate::Table),
    template("math", "Insert math block", Glyph::Math, BlockTemplate::Math),
    template("mermaid", "Insert Mermaid diagram", Glyph::Mermaid, BlockTemplate::Mermaid),
];
pub(crate) const SLASH: &[Spec] = &[RULE, LINK, IMAGE, H1, H2];

/// Editor formatting shortcut for the focused editor's edit-command character,
/// resolved through the authoritative keymap table (#198).
pub(crate) fn shortcut(ch: char) -> Option<Spec> {
    let key = crate::keymap::editor_shortcut_key(ch)?;
    ACTIONS.into_iter().find(|spec| spec.key == key)
}

enum Invocation { Direct(u64), Menu(Target), Slash(Target, Slot) }

impl State {
    pub(crate) fn run_cell_editor_command(&mut self, target: crate::workspace::live_edit::CellFormatTarget, spec: Spec, trigger: &'static str, tx: &mut Tx) {
        let Some(action)=spec.cell_inline_action() else {return;};
        crate::op_log::set_trigger(trigger);
        let trace=crate::op_log::CommandTrace::begin(self,spec.key);
        self.format_live_cell(target,action,tx);
        trace.finish(self);
    }
    pub(crate) fn run_editor_command(&mut self, expected: u64, spec: Spec, tx: &mut Tx) {
        self.run_editor_command_from(expected, spec, "toolbar", tx);
    }
    pub(crate) fn run_editor_command_from(&mut self, expected: u64, spec: Spec, trigger: &'static str, tx: &mut Tx) {
        crate::op_log::set_trigger(trigger);
        self.dispatch_editor_command(spec, Invocation::Direct(expected), tx);
    }
    pub(crate) fn run_editor_menu_command(&mut self, target: Target, spec: Spec, tx: &mut Tx) {
        crate::op_log::set_trigger("more_menu");
        self.dispatch_editor_command(spec, Invocation::Menu(target), tx);
    }
    pub(super) fn run_editor_slash_command(&mut self, target: Target, slot: Slot, spec: Spec, tx: &mut Tx) {
        crate::op_log::set_trigger("slash");
        self.dispatch_editor_command(spec, Invocation::Slash(target, slot), tx);
    }

    /// A contextual Enter command, not an unconditional replacement of the
    /// native editor's Enter. The same Target and undo transaction apply.
    pub(crate) fn run_list_enter(&mut self, expected: u64, tx: &mut Tx) -> bool {
        if self.menu.is_open() || self.tab_context.is_some() || self.formatting.menu.is_some() { return false; }
        #[cfg(feature = "table-structure-edit")]
        if self.table_menu().is_some() { return false; }
        let Some(target) = self.format_target() else { return false; };
        if target.id != expected || target.caret[0] != target.caret[1] { return false; }
        let Some(doc) = self.active_doc() else { return false; };
        let editor = doc.editor();
        if doc.disk_changed || editor.is_secure() || editor.is_rich() { return false; }
        let Some(patch) = formatting::plan_list_enter(&editor.text, target.caret[0]) else { return false; };
        let new_len = editor.text.len() - patch.range.len() + patch.replacement.len() + usize::from(doc.bom) * 3;
        if new_len as u64 > nomder_core::files::MAX_BYTES { return false; }
        if let Some(budget) = editor.input_budget()
            && budget.measure(&editor.text[..patch.range.start]) + budget.measure(&editor.text[patch.range.end..])
                + budget.measure(&patch.replacement) > budget.max() { return false; }
        self.apply_format_patch(target, patch, tx);
        true
    }

    fn dispatch_editor_command(&mut self, spec: Spec, invocation: Invocation, tx: &mut Tx) {
        let trace = crate::op_log::CommandTrace::begin(self, spec.key);
        self.dispatch_editor_command_inner(spec, invocation, tx);
        trace.finish(self);
    }

    fn dispatch_editor_command_inner(&mut self, spec: Spec, invocation: Invocation, tx: &mut Tx) {
        // The slash token is a specialized proven selection, not a second
        // editor or writer. It must retain its existing exact replacement guard.
        if let Invocation::Slash(target, slot) = invocation {
            if spec.slash_label.is_none() || self.format_target() != Some(target) { return; }
            if let Command::Reference(kind) = spec.command {
                self.begin_insert_from_slash(target, kind, slot, tx);
                return;
            }
            let Some(doc) = self.active_doc() else { return };
            let Some(plain) = slot.source_without_slash(&doc.editor().text) else { return };
            let patch = match spec.command {
                Command::Rule => insert::rule(&plain, [slot.byte; 2]).ok(),
                Command::Format(action) => formatting::plan(&plain, [slot.byte; 2], action).ok().flatten(),
                _ => None,
            };
            if let Some(patch) = patch.and_then(|p| slot.replacing_slash(p)) {
                self.apply_format_patch(target, patch, tx);
            } else {
                self.formatting.notice = Some((target.id, "This command cannot safely change this line."));
                tx.focus("input", false);
            }
            return;
        }
        match (spec.command, invocation) {
            (Command::Format(action), Invocation::Direct(id)) => self.format_source(id, action, tx),
            (Command::Format(action), Invocation::Menu(target)) => self.format_from_menu(target, action, tx),
            (command, Invocation::Direct(id)) => {
                if self.active_id() == Some(id) && let Some(target) = self.format_target() {
                    self.dispatch_nonformat(command, target, tx);
                }
            }
            (command, Invocation::Menu(target)) => self.dispatch_nonformat(command, target, tx),
            (_, Invocation::Slash(..)) => unreachable!(),
        }
    }
    fn dispatch_nonformat(&mut self, command: Command, target: Target, tx: &mut Tx) {
        match command {
            Command::Reference(kind) => self.begin_insert(target, kind, tx),
            Command::Rule => self.insert_rule(target, tx),
            Command::Template(kind) => self.insert_template(target, kind, tx),
            Command::Format(_) => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_unique_registry_and_valid_routes() {
        let specs = HEADINGS.into_iter().chain(ACTIONS).chain([CHECKED_TASK, RULE, LINK, IMAGE]).chain(TEMPLATES).collect::<Vec<_>>();
        assert_eq!(specs.len(), 23);
        let mut ids = std::collections::HashSet::new();
        let mut menu = std::collections::HashSet::new();
        for spec in &specs {
            assert!(ids.insert(spec.key));
            assert!(menu.insert(spec.menu_key));
            assert!(!spec.label.is_empty());
            assert_eq!(spec.slash_label.is_some(), SLASH.contains(spec));
        }
        assert_eq!(SLASH.iter().map(|s| s.key).collect::<Vec<_>>(), ["rule", "link", "image", "h1", "h2"]);
        assert_eq!(shortcut('b').unwrap().command, Command::Format(Action::Bold));
        assert_eq!(shortcut('i').unwrap().command, Command::Format(Action::Italic));
        assert!(shortcut('x').is_none());
    }
}
