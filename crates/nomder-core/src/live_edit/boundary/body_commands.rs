//! One canonical transaction family for certified editable-source body
//! objects. Class chooses the proof; generic writers get no object capability.
use super::{
    BlockRoot, Projection, Refusal, Splice, StructuralChange, candidate, map_pos, map_span,
    valid_endpoint,
};
use crate::formatting::{Patch, insert::{self, Error}};
use crate::live_edit::{BodyClass, BodyObject, DiagramObject, MathObject};
use std::{collections::BTreeSet, ops::Range};

type Lookup<K> = for<'a> fn(&'a Projection, usize) -> Option<&'a BodyObject<K>>;
type Normalize<K> = fn(&BodyObject<K>, &str) -> Result<String, Refusal>;
type InsertPlan = fn(&str, [usize; 2], &str) -> Result<Patch, Error>;

fn verify_family<K: Eq>(
    old: &[BodyObject<K>],
    new: &[BodyObject<K>],
    raw: &str,
    want: &str,
    edits: &[Splice],
    old_active: Option<usize>,
    new_active: Option<usize>,
) -> Result<(), Refusal> {
    if old_active.is_some_and(|x| old.iter().all(|m| m.source.start != x))
        || new_active.is_some_and(|x| new.iter().all(|m| m.source.start != x))
    {
        return Err(Refusal::Stale);
    }
    let mut later = new.iter().filter(|m| Some(m.source.start) != new_active);
    for a in old.iter().filter(|m| Some(m.source.start) != old_active) {
        let b = later.next().ok_or(Refusal::Structural)?;
        if map_span(edits, &a.source).as_ref() != Some(&b.source)
            || map_span(edits, &a.root).as_ref() != Some(&b.root)
            || map_span(edits, &a.hidden).as_ref() != Some(&b.hidden)
            || map_span(edits, &a.body).as_ref() != Some(&b.body)
            || a.kind != b.kind
            || a.source_snapshot() != b.source_snapshot()
            || raw.get(a.hidden.clone()) != want.get(b.hidden.clone())
        {
            return Err(Refusal::Structural);
        }
    }
    if later.next().is_some() {
        return Err(Refusal::Structural);
    }
    Ok(())
}

fn touches_hidden<K>(objects: &[BodyObject<K>], range: &Range<usize>) -> bool {
    objects.iter().any(|m| {
        range.start < m.hidden.end && m.hidden.start < range.end
            || range.is_empty() && m.hidden.start <= range.start && range.start < m.hidden.end
    })
}

impl Projection {
    /// Ordinary source writers cannot introduce or mutate any hidden body.
    pub(in crate::live_edit) fn verify_body_regions(
        &self, raw: &str, want: &str, next: &Self, edits: &[Splice],
    ) -> Result<(), Refusal> {
        self.verify_other_bodies(raw, want, next, edits, None, None, None)
    }

    fn verify_other_bodies(
        &self,
        raw: &str,
        want: &str,
        next: &Self,
        edits: &[Splice],
        class: Option<BodyClass>,
        old_active: Option<usize>,
        new_active: Option<usize>,
    ) -> Result<(), Refusal> {
        let skip = |want: BodyClass, at| if class == Some(want) { at } else { None };
        verify_family(
            &self.math_objects, &next.math_objects, raw, want, edits,
            skip(BodyClass::Math, old_active), skip(BodyClass::Math, new_active),
        )?;
        verify_family(
            &self.diagram_objects, &next.diagram_objects, raw, want, edits,
            skip(BodyClass::Mermaid, old_active), skip(BodyClass::Mermaid, new_active),
        )
    }

    pub fn preserves_body_objects_for_explicit_patch(
        &self, raw: &str, range: Range<usize>, replacement: &str,
    ) -> bool {
        if self.require_current(raw).is_err()
            || !valid_endpoint(raw, range.start)
            || !valid_endpoint(raw, range.end)
            || touches_hidden(&self.math_objects, &range)
            || touches_hidden(&self.diagram_objects, &range)
        {
            return false;
        }
        let edits = [Splice { source: range, insert: replacement.to_owned() }];
        let Ok(want) = candidate(raw, &edits) else { return false };
        let Ok(next) = self.reproject(&want) else { return false };
        self.verify_body_regions(raw, &want, &next, &edits).is_ok()
    }

    /// Existing math callers/acceptance keep their original API; the shared
    /// guard is at least as strict after a new body class is introduced.
    pub fn preserves_math_for_explicit_patch(
        &self, raw: &str, range: Range<usize>, replacement: &str,
    ) -> bool {
        self.preserves_body_objects_for_explicit_patch(raw, range, replacement)
    }

    fn object_root_hidden(&self, class: BodyClass, at: usize) -> Option<(&Range<usize>, &Range<usize>)> {
        match class {
            BodyClass::Math => self.math(at).map(|m| (&m.root, &m.hidden)),
            BodyClass::Mermaid => self.diagram(at).map(|m| (&m.root, &m.hidden)),
        }
    }

    fn body_anchor(&self, class: BodyClass, at: (usize, usize)) -> bool {
        match class {
            BodyClass::Math => self.math_anchor_selection(at),
            BodyClass::Mermaid => self.diagram_anchor_selection(at),
        }
    }

    /// Only the explicitly addressed body root/hidden range may differ.
    fn verify_body_others(
        &self,
        raw: &str,
        want: &str,
        next: &Self,
        edits: &[Splice],
        class: BodyClass,
        old_active: Option<usize>,
        new_active: Option<usize>,
    ) -> Result<(), Refusal> {
        self.verify_items(raw, want, next, edits, &BTreeSet::new(), &[], None)?;
        self.verify_code_regions(raw, want, next, edits, None)?;
        self.verify_table_regions(raw, want, next, edits, None)?;
        self.verify_image_regions(raw, want, next, edits, None)?;
        self.verify_other_bodies(raw, want, next, edits, Some(class), old_active, new_active)?;

        let old = old_active.and_then(|x| self.object_root_hidden(class, x));
        let new = new_active.and_then(|x| next.object_root_hidden(class, x));
        let former = self.roots.iter().filter(|r| old.is_none_or(|(root, _)| *root != r.source));
        let mut later = next.roots.iter().filter(|r| new.is_none_or(|(root, _)| *root != r.source));
        for a in former {
            let b = later.next().ok_or(Refusal::Structural)?;
            let expected = BlockRoot {
                source: map_span(edits, &a.source).ok_or(Refusal::Structural)?,
                kind: a.kind,
                supported: a.supported,
            };
            if expected != *b || raw.get(a.source.clone()) != want.get(b.source.clone()) {
                return Err(Refusal::Structural);
            }
        }
        if later.next().is_some() { return Err(Refusal::Structural); }

        let former = self.hidden.iter().filter(|h| old.is_none_or(|(_, hidden)| *hidden != h.source));
        let mut later = next.hidden.iter().filter(|h| new.is_none_or(|(_, hidden)| *hidden != h.source));
        for a in former {
            let b = later.next().ok_or(Refusal::Structural)?;
            if map_span(edits, &a.source).as_ref() != Some(&b.source)
                || a.open != b.open
                || raw.get(a.source.clone()) != want.get(b.source.clone())
            {
                return Err(Refusal::Structural);
            }
        }
        if later.next().is_some() { return Err(Refusal::Structural); }
        Ok(())
    }

    fn plan_body_edit<K: Eq>(
        &self,
        raw: &str,
        start: usize,
        before: (usize, usize),
        draft: &str,
        class: BodyClass,
        lookup: Lookup<K>,
        normalize: Normalize<K>,
    ) -> Result<Option<StructuralChange>, Refusal> {
        self.require_current(raw)?;
        let old = lookup(self, start).ok_or(Refusal::Stale)?;
        if !valid_endpoint(raw, before.0) || !valid_endpoint(raw, before.1) {
            return Err(Refusal::Boundary);
        }
        let body = normalize(old, draft)?;
        if body == old.body_text() {
            return Ok(None);
        }
        let edits = [Splice { source: old.body.clone(), insert: body.clone() }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let new = lookup(&next, start).ok_or(Refusal::Structural)?;
        if new.kind != old.kind
            || new.body_text() != body
            || new.opener() != old.opener()
            || new.closer() != old.closer()
            || new.source.end != map_pos(&edits, old.source.end, true).ok_or(Refusal::Boundary)?
            || new.root.end != map_pos(&edits, old.root.end, true).ok_or(Refusal::Boundary)?
            || new.hidden.end != map_pos(&edits, old.hidden.end, true).ok_or(Refusal::Boundary)?
            || new.root.start != old.root.start
            || new.hidden.start != old.hidden.start
            || new.anchor != old.anchor
            || new.display_row != old.display_row
            || next.visible != self.visible
            || next.runs != self.runs
            || next.raw_blocks != self.raw_blocks
        {
            return Err(Refusal::Structural);
        }
        let i = self.roots.iter().position(|r| r.source == old.root).ok_or(Refusal::Stale)?;
        self.verify_roots(&want, &next, &edits, i..i+1)?;
        self.verify_body_others(raw, &want, &next, &edits, class, Some(start), Some(start))?;
        Ok(Some(StructuralChange {
            expected: raw.to_owned(), source_before: before, candidate: want, source_after: (start, start), next,
        }))
    }

    fn plan_body_remove<K>(
        &self, raw: &str, start: usize, before: (usize, usize), class: BodyClass, lookup: Lookup<K>,
    ) -> Result<StructuralChange, Refusal> {
        self.require_current(raw)?;
        let old = lookup(self, start).ok_or(Refusal::Stale)?;
        if !valid_endpoint(raw, before.0) || !valid_endpoint(raw, before.1) {
            return Err(Refusal::Boundary);
        }
        let edits = [Splice { source: old.source.clone(), insert: String::new() }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        self.verify_body_others(raw, &want, &next, &edits, class, Some(start), None)?;
        let mut visible = self.visible.clone();
        let mut trivia = String::new();
        trivia.push_str(raw.get(old.hidden.start..old.source.start).ok_or(Refusal::Stale)?);
        trivia.push_str(raw.get(old.source.end..old.hidden.end).ok_or(Refusal::Stale)?);
        visible.insert_str(old.anchor, &trivia);
        if next.visible != visible { return Err(Refusal::Structural); }
        let a = next.to_display(start);
        if next.source_selection(a, a).ok() != Some((start, start)) {
            return Err(Refusal::Structural);
        }
        Ok(StructuralChange {
            expected: raw.to_owned(), source_before: before, candidate: want, source_after: (start, start), next,
        })
    }

    fn plan_body_insert<K>(
        &self,
        raw: &str,
        before: (usize, usize),
        draft: &str,
        class: BodyClass,
        lookup: Lookup<K>,
        insert_plan: InsertPlan,
    ) -> Result<StructuralChange, Refusal> {
        self.require_current(raw)?;
        if before.0 != before.1 || !valid_endpoint(raw, before.0) {
            return Err(Refusal::Boundary);
        }
        let caret = self.to_display(before.0);
        if self.source_selection(caret, caret).ok() != Some(before) { return Err(Refusal::Boundary); }
        let patch = insert_plan(raw, [before.0, before.1], draft).map_err(|e| {
            if e == Error::TooLarge { Refusal::Limit } else { Refusal::Structural }
        })?;
        let start = patch.selection[0];
        let edits = [Splice { source: patch.range.clone(), insert: patch.replacement.clone() }];
        let want = candidate(raw, &edits)?;
        let next = self.reproject(&want)?;
        let new = lookup(&next, start).ok_or(Refusal::Structural)?;
        let inserted = patch.range.start..patch.range.start + patch.replacement.len();
        if new.hidden.start < inserted.start || new.hidden.end > inserted.end {
            return Err(Refusal::Structural);
        }
        self.verify_body_others(raw, &want, &next, &edits, class, None, Some(start))?;
        let a = self.to_display(patch.range.start);
        let b = self.to_display(patch.range.end);
        if self.touches_embedded_object(a, b) { return Err(Refusal::Structural); }
        let mut visible = self.visible.clone();
        let mut insertion = String::new();
        insertion.push_str(want.get(inserted.start..new.hidden.start).ok_or(Refusal::Boundary)?);
        insertion.push_str(want.get(new.hidden.end..inserted.end).ok_or(Refusal::Boundary)?);
        visible.replace_range(a..b, &insertion);
        if next.visible != visible || !next.body_anchor(class, (start, start)) {
            return Err(Refusal::Structural);
        }
        Ok(StructuralChange {
            expected: raw.to_owned(), source_before: before, candidate: want, source_after: (start, start), next,
        })
    }

    pub fn plan_math_edit(
        &self, raw: &str, start: usize, before: (usize, usize), draft: &str,
    ) -> Result<Option<StructuralChange>, Refusal> {
        self.plan_body_edit(raw, start, before, draft, BodyClass::Math, Self::math, MathObject::draft_text)
    }
    pub fn plan_math_remove(&self, raw: &str, start: usize, before: (usize, usize)) -> Result<StructuralChange, Refusal> {
        self.plan_body_remove(raw, start, before, BodyClass::Math, Self::math)
    }
    pub fn plan_math_insert(&self, raw: &str, before: (usize, usize), draft: &str) -> Result<StructuralChange, Refusal> {
        self.plan_body_insert(raw, before, draft, BodyClass::Math, Self::math, insert::live_math_formula)
    }
    pub fn plan_diagram_edit(
        &self, raw: &str, start: usize, before: (usize, usize), draft: &str,
    ) -> Result<Option<StructuralChange>, Refusal> {
        self.plan_body_edit(raw, start, before, draft, BodyClass::Mermaid, Self::diagram, DiagramObject::draft_text)
    }
    pub fn plan_diagram_remove(
        &self, raw: &str, start: usize, before: (usize, usize),
    ) -> Result<StructuralChange, Refusal> {
        self.plan_body_remove(raw, start, before, BodyClass::Mermaid, Self::diagram)
    }
    pub fn plan_diagram_insert(&self, raw: &str, before: (usize, usize), draft: &str) -> Result<StructuralChange, Refusal> {
        self.plan_body_insert(raw, before, draft, BodyClass::Mermaid, Self::diagram, insert::live_mermaid_diagram)
    }
}
