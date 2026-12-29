//! Headless multi-root file-tree projection, stable node IDs, coalesced
//! incremental refresh scheduling, and monotonic generation stale-result guards (#224).
//!
//! Kept strictly separate from `crate::search` (#201 fuzzy search / `PackedPaths`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Component, Path};

#[cfg(test)]
mod tests;

/// Monotonic identifier assigned to each mounted workspace root.
/// Never reused after root removal so stale background results are always rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RootId(pub u64);

/// Deterministically builds a collision-free stable node ID from a root ID and
/// relative path. Two roots with identical basenames (e.g. `/a/docs` and
/// `/b/docs`) receive distinct `RootId`s and therefore never collide.
pub fn stable_node_id(root_id: RootId, relative: &Path) -> String {
    let mut out = format!("r{}:", root_id.0);
    let mut first = true;
    for comp in relative.components() {
        if let Component::Normal(seg) = comp {
            if !first {
                out.push('/');
            }
            first = false;
            out.push_str(&seg.to_string_lossy());
        }
    }
    out
}

/// Viewport window slice over the flattened visible-row projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewportWindow {
    pub start: usize,
    pub end: usize,
    pub total_rows: usize,
}

impl ViewportWindow {
    pub fn realized_count(&self) -> usize {
        self.end.saturating_sub(self.start)
    }
}

/// Computes the realized row range `start..end` for a virtualized tree viewport.
pub fn compute_viewport_window(
    total_rows: usize,
    scroll_offset_px: f32,
    viewport_height_px: f32,
    row_height_px: f32,
    overscan_rows: usize,
) -> ViewportWindow {
    if total_rows == 0 || viewport_height_px <= 0.0 || row_height_px <= 0.0 {
        return ViewportWindow { start: 0, end: 0, total_rows };
    }
    let scroll = scroll_offset_px.max(0.0);
    let first_visible = (scroll / row_height_px).floor() as usize;
    let visible_count = (viewport_height_px / row_height_px).ceil() as usize + 1;
    let start = first_visible.saturating_sub(overscan_rows).min(total_rows);
    let end = first_visible
        .saturating_add(visible_count)
        .saturating_add(overscan_rows)
        .min(total_rows);
    ViewportWindow { start, end, total_rows }
}

/// One row in the cached flattened visible-row projection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisibleRow {
    pub id: String,
    pub root_id: RootId,
    pub depth: u32,
    pub is_dir: bool,
    pub is_expanded: bool,
    pub has_children: bool,
}

/// Minimal child descriptor supplied when reconciling one folder's direct entries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildSpec {
    pub id: String,
    pub is_dir: bool,
}

/// Result of incrementally reconciling one folder's children.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffOutcome {
    /// Identical entries in identical order; zero projection invalidation.
    NoChange,
    /// Existing children remained an exact prefix and only new entries were appended.
    AppendOnly { added: Vec<String> },
    /// Entries were removed, reordered, or replaced; only this folder was invalidated.
    Reconciled { retained: usize, added: usize, removed: usize },
}

#[derive(Clone, Debug)]
struct RootEntry {
    root_id: RootId,
    node_id: String,
    generation: u64,
}

#[derive(Clone, Debug)]
struct ProjectionNode {
    id: String,
    root_id: RootId,
    is_dir: bool,
    is_expanded: bool,
    loaded: bool,
    children: Vec<String>,
    generation: u64,
}

/// Cached flattened visible-row projection and monotonic generation ledger
/// for a multi-root file tree.
#[derive(Default)]
pub struct MultiRootProjection {
    roots: Vec<RootEntry>,
    nodes: HashMap<String, ProjectionNode>,
    next_root_id: u64,
    global_gen: u64,
    rows: Vec<VisibleRow>,
    row_index: HashMap<String, usize>,
    dirty: bool,
    projection_version: u64,
    watched_version: u64,
    rebuild_count: u64,
}

impl MultiRootProjection {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn global_generation(&self) -> u64 {
        self.global_gen
    }

    pub fn projection_version(&self) -> u64 {
        self.projection_version
    }

    pub fn watched_version(&self) -> u64 {
        self.watched_version
    }

    pub fn rebuild_count(&self) -> u64 {
        self.rebuild_count
    }

    pub fn root_count(&self) -> usize {
        self.roots.len()
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    pub fn contains(&self, id: &str) -> bool {
        self.nodes.contains_key(id)
    }

    pub fn root_id_of(&self, node_id: &str) -> Option<RootId> {
        self.nodes.get(node_id).map(|n| n.root_id)
    }

    pub fn root_generation(&self, root_id: RootId) -> Option<u64> {
        self.roots.iter().find(|r| r.root_id == root_id).map(|r| r.generation)
    }

    pub fn node_generation(&self, node_id: &str) -> Option<u64> {
        self.nodes.get(node_id).map(|n| n.generation)
    }

    pub fn children_of(&self, node_id: &str) -> Option<&[String]> {
        self.nodes.get(node_id).map(|n| n.children.as_slice())
    }

    pub fn is_expanded(&self, node_id: &str) -> bool {
        self.nodes.get(node_id).is_some_and(|n| n.is_expanded)
    }

    /// Allocates a new monotonic `RootId` and mounts its root branch node.
    pub fn add_root(&mut self, expanded: bool, loaded: bool) -> (RootId, String, u64) {
        self.next_root_id += 1;
        self.global_gen += 1;
        let root_id = RootId(self.next_root_id);
        let node_id = stable_node_id(root_id, Path::new(""));
        let generation = self.global_gen;
        self.roots.push(RootEntry { root_id, node_id: node_id.clone(), generation });
        self.nodes.insert(
            node_id.clone(),
            ProjectionNode {
                id: node_id.clone(),
                root_id,
                is_dir: true,
                is_expanded: expanded,
                loaded,
                children: Vec::new(),
                generation,
            },
        );
        self.mark_dirty(true);
        (root_id, node_id, generation)
    }

    /// Removes a root and all its descendants. Bumps global generation so any
    /// in-flight background scan targeting the removed root is rejected as stale.
    pub fn remove_root(&mut self, root_node_id: &str) -> Option<(RootId, u64, usize)> {
        let pos = self.roots.iter().position(|r| r.node_id == root_node_id)?;
        let entry = self.roots.remove(pos);
        self.global_gen += 1;
        let removed = self.remove_subtree(&entry.node_id);
        self.mark_dirty(true);
        Some((entry.root_id, self.global_gen, removed))
    }

    /// Updates expansion state for one directory node and bumps its generation
    /// so stale background loads/restores cannot overwrite user interaction.
    pub fn set_expanded(&mut self, node_id: &str, expanded: bool) -> Option<u64> {
        let (generation, changed) = {
            let node = self.nodes.get_mut(node_id)?;
            if !node.is_dir {
                return None;
            }
            self.global_gen += 1;
            node.generation = self.global_gen;
            let changed = node.is_expanded != expanded;
            node.is_expanded = expanded;
            (node.generation, changed)
        };
        if changed {
            self.mark_dirty(true);
        }
        Some(generation)
    }

    pub fn set_loaded(&mut self, node_id: &str, loaded: bool) -> bool {
        let Some(node) = self.nodes.get_mut(node_id) else {
            return false;
        };
        let changed = node.loaded != loaded;
        node.loaded = loaded;
        if changed {
            self.watched_version += 1;
        }
        changed
    }

    pub fn bump_node_generation(&mut self, node_id: &str) -> Option<u64> {
        let node = self.nodes.get_mut(node_id)?;
        self.global_gen += 1;
        node.generation = self.global_gen;
        Some(node.generation)
    }

    /// Checks whether a background job's captured generations are still current.
    /// Returns `true` if stale (must be dropped).
    pub fn is_stale(
        &self,
        root_id: RootId,
        expected_root_gen: u64,
        node_id: Option<&str>,
        expected_node_gen: Option<u64>,
    ) -> bool {
        if self.root_generation(root_id) != Some(expected_root_gen) {
            return true;
        }
        if let (Some(id), Some(expected)) = (node_id, expected_node_gen) {
            if self.node_generation(id) != Some(expected) {
                return true;
            }
        }
        false
    }

    /// Incrementally reconciles one directory's direct children in O(K) time.
    /// Unchanged subtrees retain their IDs, expansion states, and descendants.
    pub fn reconcile_children(
        &mut self,
        parent_id: &str,
        next_children: &[ChildSpec],
    ) -> Option<DiffOutcome> {
        let (root_id, old_children) = {
            let parent = self.nodes.get(parent_id)?;
            if !parent.is_dir {
                return None;
            }
            (parent.root_id, parent.children.clone())
        };

        // Fast path: exact match in order and kind -> zero work, zero invalidation.
        if old_children.len() == next_children.len()
            && old_children.iter().zip(next_children).all(|(old_id, spec)| {
                old_id == &spec.id
                    && self.nodes.get(old_id).is_some_and(|n| n.is_dir == spec.is_dir)
            })
        {
            return Some(DiffOutcome::NoChange);
        }

        // Fast path: append-only (existing children are an exact prefix).
        if next_children.len() > old_children.len()
            && old_children.iter().zip(next_children).all(|(old_id, spec)| {
                old_id == &spec.id
                    && self.nodes.get(old_id).is_some_and(|n| n.is_dir == spec.is_dir)
            })
        {
            let mut added = Vec::with_capacity(next_children.len() - old_children.len());
            for spec in &next_children[old_children.len()..] {
                if self.nodes.contains_key(&spec.id) {
                    continue;
                }
                self.global_gen += 1;
                self.nodes.insert(
                    spec.id.clone(),
                    ProjectionNode {
                        id: spec.id.clone(),
                        root_id,
                        is_dir: spec.is_dir,
                        is_expanded: false,
                        loaded: false,
                        children: Vec::new(),
                        generation: self.global_gen,
                    },
                );
                added.push(spec.id.clone());
            }
            if let Some(parent) = self.nodes.get_mut(parent_id) {
                parent.children.extend(added.iter().cloned());
            }
            if !added.is_empty() {
                self.mark_dirty(false);
            }
            return Some(DiffOutcome::AppendOnly { added });
        }

        // General O(K) incremental diff for this single folder.
        let next_map: HashMap<&str, bool> =
            next_children.iter().map(|s| (s.id.as_str(), s.is_dir)).collect();
        let mut retained_set: HashSet<String> = HashSet::with_capacity(old_children.len());
        let mut removed = 0usize;

        for old_id in &old_children {
            let keep = next_map
                .get(old_id.as_str())
                .is_some_and(|&dir| self.nodes.get(old_id).is_some_and(|n| n.is_dir == dir));
            if keep {
                retained_set.insert(old_id.clone());
            } else {
                removed += self.remove_subtree(old_id);
            }
        }

        let mut final_children = Vec::with_capacity(next_children.len());
        let mut added = 0usize;
        for spec in next_children {
            if retained_set.contains(&spec.id) {
                final_children.push(spec.id.clone());
            } else if !self.nodes.contains_key(&spec.id) {
                self.global_gen += 1;
                self.nodes.insert(
                    spec.id.clone(),
                    ProjectionNode {
                        id: spec.id.clone(),
                        root_id,
                        is_dir: spec.is_dir,
                        is_expanded: false,
                        loaded: false,
                        children: Vec::new(),
                        generation: self.global_gen,
                    },
                );
                final_children.push(spec.id.clone());
                added += 1;
            }
        }

        if let Some(parent) = self.nodes.get_mut(parent_id) {
            parent.children = final_children;
        }
        self.mark_dirty(true);
        Some(DiffOutcome::Reconciled {
            retained: retained_set.len(),
            added,
            removed,
        })
    }

    /// Returns the cached flattened visible-row projection, rebuilding only if dirty.
    pub fn visible_rows(&mut self) -> &[VisibleRow] {
        if self.dirty {
            self.rebuild_visible_rows();
        }
        &self.rows
    }

    pub fn visible_len(&mut self) -> usize {
        self.visible_rows().len()
    }

    pub fn row_index_of(&mut self, id: &str) -> Option<usize> {
        if self.dirty {
            self.rebuild_visible_rows();
        }
        self.row_index.get(id).copied()
    }

    /// Returns the viewport-windowed slice of flattened visible rows so UI
    /// callers realize only visible + overscan rows even with 10k–50k entries.
    pub fn visible_window(
        &mut self,
        scroll_offset_px: f32,
        viewport_height_px: f32,
        row_height_px: f32,
        overscan_rows: usize,
    ) -> (ViewportWindow, &[VisibleRow]) {
        if self.dirty {
            self.rebuild_visible_rows();
        }
        let win = compute_viewport_window(
            self.rows.len(),
            scroll_offset_px,
            viewport_height_px,
            row_height_px,
            overscan_rows,
        );
        (win, &self.rows[win.start..win.end])
    }

    fn mark_dirty(&mut self, watched_changed: bool) {
        self.dirty = true;
        self.projection_version += 1;
        if watched_changed {
            self.watched_version += 1;
        }
    }

    fn remove_subtree(&mut self, node_id: &str) -> usize {
        let mut stack = vec![node_id.to_owned()];
        let mut removed = 0usize;
        while let Some(id) = stack.pop() {
            if let Some(node) = self.nodes.remove(&id) {
                removed += 1;
                stack.extend(node.children);
            }
        }
        removed
    }

    fn rebuild_visible_rows(&mut self) {
        self.rows.clear();
        self.row_index.clear();
        let mut stack: Vec<(String, u32)> = Vec::with_capacity(64);
        for root in self.roots.iter().rev() {
            stack.push((root.node_id.clone(), 0));
        }
        while let Some((id, depth)) = stack.pop() {
            let Some(node) = self.nodes.get(&id) else {
                continue;
            };
            let idx = self.rows.len();
            self.row_index.insert(node.id.clone(), idx);
            self.rows.push(VisibleRow {
                id: node.id.clone(),
                root_id: node.root_id,
                depth,
                is_dir: node.is_dir,
                is_expanded: node.is_expanded,
                has_children: !node.children.is_empty(),
            });
            if node.is_dir && node.is_expanded {
                for child in node.children.iter().rev() {
                    stack.push((child.clone(), depth + 1));
                }
            }
        }
        self.dirty = false;
        self.rebuild_count += 1;
    }
}

/// Summary of coalescing a batch of dirty folder notifications.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoalesceReport {
    pub queued_new: usize,
    pub coalesced: usize,
    pub dropped: usize,
}

/// Bounded, deduplicated FIFO coalescer for filesystem watcher folder refreshes.
/// Prevents bursty OS notifications from being dropped at small queue limits
/// while ensuring each affected folder is refreshed incrementally.
pub struct RefreshCoalescer {
    queue: VecDeque<String>,
    queued: HashSet<String>,
    capacity: usize,
    total_coalesced: u64,
    total_dropped: u64,
}

impl Default for RefreshCoalescer {
    fn default() -> Self {
        Self::with_capacity(512)
    }
}

impl RefreshCoalescer {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            queue: VecDeque::new(),
            queued: HashSet::new(),
            capacity: capacity.max(1),
            total_coalesced: 0,
            total_dropped: 0,
        }
    }

    pub fn enqueue(&mut self, folder_id: String) -> bool {
        if self.queued.contains(&folder_id) {
            self.total_coalesced += 1;
            return false;
        }
        if self.queue.len() >= self.capacity {
            self.total_dropped += 1;
            return false;
        }
        self.queued.insert(folder_id.clone());
        self.queue.push_back(folder_id);
        true
    }

    pub fn enqueue_batch<I>(&mut self, folder_ids: I) -> CoalesceReport
    where
        I: IntoIterator<Item = String>,
    {
        let mut report = CoalesceReport::default();
        for id in folder_ids {
            if self.queued.contains(&id) {
                self.total_coalesced += 1;
                report.coalesced += 1;
            } else if self.queue.len() >= self.capacity {
                self.total_dropped += 1;
                report.dropped += 1;
            } else {
                self.queued.insert(id.clone());
                self.queue.push_back(id);
                report.queued_new += 1;
            }
        }
        report
    }

    pub fn pop_next(&mut self) -> Option<String> {
        let id = self.queue.pop_front()?;
        self.queued.remove(&id);
        Some(id)
    }

    pub fn remove_matching(&mut self, predicate: impl Fn(&str) -> bool) -> usize {
        let before = self.queue.len();
        self.queue.retain(|id| !predicate(id));
        self.queued.retain(|id| !predicate(id));
        before.saturating_sub(self.queue.len())
    }

    pub fn len(&self) -> usize {
        self.queue.len()
    }

    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    pub fn contains(&self, id: &str) -> bool {
        self.queued.contains(id)
    }

    pub fn total_coalesced(&self) -> u64 {
        self.total_coalesced
    }

    pub fn total_dropped(&self) -> u64 {
        self.total_dropped
    }
}
