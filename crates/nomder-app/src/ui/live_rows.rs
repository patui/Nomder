//! Candidate native row-chrome adapter. Geometry only; source mutation is owned
//! by State::apply_live_task. Keep one editable TextEdit and one scroll body.
use crate::workspace::{Document, State, live_edit::InputTarget};
use nomder_core::live_edit::{LineKind, Projection, StructuralLine};
use rune::{
    Color, El, HighlightLayoutBatch, LineFill, LineLayout, NodeId, ScrollSpec, TextHighlight,
    TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Checkbox, Kit};
use std::{
    collections::BTreeMap,
    hash::{Hash, Hasher},
};

const PAD: f32 = 18.;
const GAP: f32 = 7.;
use nomder_core::live_edit::MAX_STRUCTURAL_ROWS as MAX_ROWS;
const EPS: f32 = 1. / 256.;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Ticket {
    doc: u64,
    source_model: u64,
    source_rev: u64,
    field_model: u64,
    field_rev: u64,
    input_epoch: u64,
    geometry_epoch: u64,
    image_geometry_epoch:u64,
    math_geometry_epoch:u64,
    diagram_geometry_epoch:u64,
    width: u32,
    scale: u32,
    font_epoch: u64,
    font: String,
    preview_percent: u16,
    size: u32,
    dark: bool,
}
impl Ticket {
    fn read(s: &State, target: InputTarget, size: f32) -> Option<Self> {
        let d = s.active_doc().filter(|d| target.matches(d))?;
        let l = d.live.as_ref()?;
        if !l.current(d.editor())
            || l.field.is_composing()
            || l.pending.is_some()
            || l.cell_guarded()
            || l.field.text != l.view.visible
        {
            return None;
        }
        let r = &l.rows;
        let prefs = s.appearance.current();
        if !r.width.is_finite()
            || r.width <= 2. * PAD
            || !r.scale.is_finite()
            || r.scale <= 0.
            || !size.is_finite()
            || size <= 0.
        {
            return None;
        }
        Some(Self {
            doc: d.id,
            source_model: d.editor().model_id(),
            source_rev: d.editor().content_revision(),
            field_model: l.field.model_id(),
            field_rev: l.field.content_revision(),
            input_epoch: target.epoch(),
            geometry_epoch: r.epoch,
            image_geometry_epoch:l.image_layout.epoch(),
            math_geometry_epoch:l.math_layout.epoch(),
            diagram_geometry_epoch:l.diagram_layout.epoch(),
            width: r.width.to_bits(),
            scale: r.scale.to_bits(),
            font_epoch: rune::text::font_epoch(),
            font: prefs.preview_family.clone(),
            preview_percent: prefs.preview_percent,
            size: size.to_bits(),
            dark: s.dark,
        })
    }

    fn digest(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.hash(&mut h);
        h.finish()
    }
    fn key(&self, index: usize) -> String {
        // Key only identifies a geometry read. Actual permission requires full
        // ticket equality, active InputTarget, and canonical source validation.
        format!(
            "live-row-anchor-{}-{}-{}-{}",
            self.doc,
            self.field_model,
            self.digest(),
            index
        )
    }
}

#[derive(Clone, Copy, Debug)]
struct Placed {
    owner: NodeId,
    anchor: [f32; 4],
}
#[derive(Clone)]
struct Ready {
    target: InputTarget,
    ticket: Ticket,
    rows: Vec<Placed>,
}

#[derive(Default)]
pub(crate) struct RowState {
    width: f32,
    scale: f32,
    epoch: u64,
    serial: u64,
    ready: Option<Ready>,
    failed: Option<Ticket>,
    activation: Option<u64>,
    #[cfg(feature = "table-structure-edit")]
    table_action_viewport: [u32;4],
}

impl RowState {
    #[cfg(feature = "table-structure-edit")]
    pub(crate) fn table_action_geometry(&self)->(u64,u32,u32,[u32;4]){
        (self.epoch,self.width.to_bits(),self.scale.to_bits(),self.table_action_viewport)
    }
    #[cfg(feature = "table-structure-edit")]
    pub(crate) fn remember_table_action_viewport(&mut self,rect:[f32;4])->bool{
        let stamp=rect.map(f32::to_bits);
        let changed=self.table_action_viewport!=stamp;
        self.table_action_viewport=stamp;
        changed
    }
    pub(crate) fn content_width(&self) -> Option<f32> {
        (self.width.is_finite() && self.width > 2. * PAD).then_some(self.width - 2. * PAD)
    }
    pub(crate) fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.ready = None;
        self.failed = None;
        self.activation = None;
    }
}
fn viewport_key(doc: u64, field_model: u64) -> String {
    format!("live-rows-scroll-{doc}-{field_model}")
}

fn active_rows_mut(s: &mut State, target: InputTarget) -> Option<&mut RowState> {
    let d = s.active_doc_mut().filter(|d| target.matches(d))?;
    Some(&mut d.live.as_mut()?.rows)
}

fn active(s: &State, target: InputTarget) -> Option<&Document> {
    s.active_doc().filter(|d| target.matches(d))
}

/// Fields consume Tab for list indentation. Give keyboard users an explicit
/// route to the first actually mounted task control, without moving selection
/// or allowing a stale/fallback control to take focus.
pub(super) fn focus_task_controls(s: &State, target: InputTarget, size: f32, tx: &mut Tx) -> bool {
    let Some(doc) = active(s, target) else {
        return false;
    };
    let Some(l) = doc.live.as_ref() else {
        return false;
    };
    let Some(ticket) = Ticket::read(s, target, size) else {
        return false;
    };
    let Some(ready) = l.rows.ready.as_ref().filter(|r| {
        r.ticket == ticket && r.target.matches(doc) && r.rows.len() == l.view.lines.len()
    }) else {
        return false;
    };
    if doc.has_disk_conflict() || ready.rows.is_empty() {
        return false;
    }
    let Some(task) = l
        .view
        .lines
        .iter()
        .find(|l| matches!(l.kind, LineKind::Task { .. }))
    else {
        return false;
    };
    tx.focus(format!("live-task-{}", task.row), true);
    true
}
pub(super) fn task_focus_shortcut(ev: &rune::KeyEvent) -> bool {
    ev.key == rune::Key::Function(6)
        && ev.mods.shift
        && !ev.mods.alt
        && !ev.mods.ctrl
        && !ev.mods.cmd
        && !ev.mods.logo
}

fn slot_width(line: &StructuralLine, size: f32) -> f32 {
    match &line.kind {
        LineKind::Numbered { spelling } => (size * (spelling.chars().count() as f32 + 1.)).max(24.),
        LineKind::Task { .. } | LineKind::Bullet => (size * 1.5).max(24.),
        _ => 0.,
    }
}

/// Compute each row's body origin from the actual certified list relations.
/// Siblings share a marker slot; a child marker begins at the parent's body
/// origin, independent of whether the parent is an ordinal, bullet or task.
/// Keep marker widths per parser list (not a document-wide fixed gutter).
fn structural_indents(view: &Projection, size: f32) -> Option<Vec<f32>> {
    if !size.is_finite() || size <= 0. {
        return None;
    }
    let contexts = view.list_contexts()?;
    let mut groups = BTreeMap::<usize, f32>::new();
    for c in &contexts {
        let index = view.lines.binary_search_by_key(&c.row, |l| l.row).ok()?;
        let l = view.lines.get(index)?;
        if !matches!(
            l.kind,
            LineKind::Numbered { .. } | LineKind::Task { .. } | LineKind::Bullet
        ) {
            return None;
        }
        let slot = slot_width(l, size);
        groups
            .entry(c.group_row)
            .and_modify(|w| *w = w.max(slot))
            .or_insert(slot);
    }
    let mut list = contexts.iter();
    let mut origins = BTreeMap::<usize, f32>::new();
    let mut result = Vec::with_capacity(view.lines.len());
    for l in &view.lines {
        let x = match l.kind {
            LineKind::Quote => PAD + 13.,
            LineKind::Rule => PAD,
            _ => {
                let c = list.next()?;
                if c.row != l.row {
                    return None;
                }
                let left = match c.parent_row {
                    Some(parent) => *origins.get(&parent)?,
                    None => PAD,
                };
                let x = left + groups.get(&c.group_row)? + GAP;
                origins.insert(l.row, x);
                x
            }
        };
        if !x.is_finite() {
            return None;
        }
        result.push(x);
    }
    if list.next().is_some() {
        return None;
    }
    Some(result)
}

fn eligible(
    lines: &[StructuralLine],
    visible: &str,
    size: f32,
    width: f32,
    indents: &[f32],
) -> bool {
    if lines.len() > MAX_ROWS || lines.len() != indents.len() {
        return false;
    }
    let mut starts = vec![0];
    starts.extend(visible.match_indices('\n').map(|(i, _)| i + 1));
    let count = starts.len();
    lines
        .windows(2)
        .all(|w| w[0].row < w[1].row && w[0].display_row < w[1].display_row)
        && lines.iter().zip(indents).all(|(l, x)| {
            l.display_row < count
                && l.body_start <= l.body_end
                && l.body_start >= starts[l.display_row]
                && l.body_end
                    <= starts
                        .get(l.display_row + 1)
                        .copied()
                        .unwrap_or(visible.len())
                && visible.is_char_boundary(l.body_start)
                && visible.is_char_boundary(l.body_end)
                && x.is_finite()
                && (width <= 0. || x + PAD + size < width)
        })
}

#[cfg(test)]
mod indentation_tests {
    use super::*;
    #[test]
    fn mixed_ordinal_and_checkbox_siblings_share_their_parser_list_slot() {
        let raw =
            "009) Parent\n\n010) [X] Alpha\n     - Descendant\n011) [ ] Beta\n012) [ ] Beta\n";
        let nested = "009) Parent\n\n     010) [X] Alpha\n          - Descendant\n     011) [ ] Beta\n012) [ ] Beta\n";
        let old = Projection::parse(raw).unwrap();
        let new = Projection::parse(nested).unwrap();
        for size in [15., 22.5] {
            let before = structural_indents(&old, size).unwrap();
            assert_eq!(before.len(), 5);
            assert_eq!(before[0], before[1]);
            assert_eq!(before[1], before[3]);
            assert_eq!(before[3], before[4]);
            assert!(before[2] > before[1]);
            let after = structural_indents(&new, size).unwrap();
            assert_eq!(after[0], before[0]);
            assert_eq!(after[4], after[0]);
            assert_eq!(after[1], after[3]);
            assert!(after[1] > after[0] && after[2] > after[1]);
            assert!(eligible(&new.lines, &new.visible, size, 620., &after));
            assert!(!eligible(&new.lines, &new.visible, size, after[2], &after));
        }
    }
    #[test]
    fn unrelated_lists_do_not_inherit_another_groups_wide_ordinal_slot() {
        let p = Projection::parse("123456789) Long\n\n- First\n- Second\n").unwrap();
        let x = structural_indents(&p, 15.).unwrap();
        assert_eq!(x.len(), 3);
        assert!(x[0] > x[1]);
        assert_eq!(x[1], x[2]);
    }
}

mod activation;
mod geometry;
mod render;
pub(crate) use render::chrome;
