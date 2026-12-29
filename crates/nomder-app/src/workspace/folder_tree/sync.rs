//! Incremental reconciliation, workspace persistence, and deferred expansion restoration (#224).
use super::{FolderTree, Load, MAX_NODES, MAX_QUEUE, Node, diag, scan};
use nomder_core::file_tree::{ChildSpec, DiffOutcome, stable_node_id};
use nomder_core::folder_workspace::{Root, Snapshot, Store};
use rune::Tx;
use rune_kit::TreeModel;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

impl FolderTree {
    // Incrementally reconciles ONLY the affected folder in O(K) time via
    // `MultiRootProjection`. Append-only updates insert directly into
    // `TreeModel` with zero full-tree rebuild.
    pub(super) fn reconcile(&mut self, parent: &str, listing: scan::Listing, elapsed_us: u64) -> bool {
        let Some(root_path) = self.root_path(parent) else { return false };
        let Some(rid) = self.projection.root_id_of(parent) else { return false };

        let old_subtree = self.tree.subtree(parent).count().saturating_sub(1);
        let before_map: HashMap<String, (PathBuf, bool)> = self
            .tree
            .children(Some(parent))
            .filter_map(|id| self.tree.get(id).map(|n| (id.to_owned(), (n.path.clone(), n.dir))))
            .collect();

        let mut next_keys = Vec::with_capacity(listing.entries.len());
        let mut retained_subtree_nodes = 0usize;
        for entry in &listing.entries {
            let rel = entry.path.strip_prefix(&root_path).unwrap_or(&entry.path);
            let key = stable_node_id(rid, rel);
            if before_map
                .get(&key)
                .is_some_and(|(p, d)| *p == entry.path && *d == entry.dir)
            {
                retained_subtree_nodes += self.tree.subtree(&key).count();
            }
            next_keys.push(key);
        }

        let mut room = MAX_NODES
            .saturating_sub(self.tree.len().saturating_sub(old_subtree))
            .saturating_sub(retained_subtree_nodes);
        let mut truncated = listing.limited;
        let need = listing.entries.len();

        let mut specs = Vec::with_capacity(need);
        let mut target_nodes: Vec<(String, Node)> = Vec::with_capacity(need);
        for (entry, key) in listing.entries.into_iter().zip(next_keys) {
            let existed = before_map
                .get(&key)
                .is_some_and(|(p, d)| *p == entry.path && *d == entry.dir);
            let cost = usize::from(!existed);
            if cost > room {
                truncated = true;
                continue;
            }
            room -= cost;
            let node = if existed {
                self.tree.get(&key).expect("retained entry").clone()
            } else {
                Node { path: entry.path, title: entry.title, dir: entry.dir, load: Load::Unseen }
            };
            specs.push(ChildSpec { id: key.clone(), is_dir: node.dir });
            target_nodes.push((key, node));
        }

        let Some(diff) = self.projection.reconcile_children(parent, &specs) else {
            return false;
        };

        match diff {
            DiffOutcome::NoChange => return false,
            DiffOutcome::AppendOnly { ref added } => {
                // Fast path: insert ONLY the appended nodes into TreeModel; zero full-tree rebuild!
                let added_set: HashSet<&str> = added.iter().map(String::as_str).collect();
                for (key, node) in target_nodes {
                    if added_set.contains(key.as_str()) {
                        if node.dir {
                            self.tree.insert_branch(Some(parent), key, node);
                        } else {
                            self.tree.insert(Some(parent), key, node);
                        }
                    }
                }
            }
            DiffOutcome::Reconciled { .. } => {
                let chosen = self.tree.cursor().map(str::to_owned);
                let mut ancestors = Vec::new();
                let mut cursor = chosen.as_deref();
                while let Some(id) = cursor {
                    ancestors.push(id.to_owned());
                    cursor = self.tree.parent(id);
                }
                fn insert_tree(
                    tree: &mut TreeModel<Node>,
                    old: &TreeModel<Node>,
                    parent: Option<&str>,
                    id: &str,
                    node: Node,
                    changed: &str,
                    entries: &[(String, Node)],
                ) {
                    let dir = node.dir;
                    if dir {
                        tree.insert_branch(parent, id.to_owned(), node);
                    } else {
                        tree.insert(parent, id.to_owned(), node);
                    }
                    if !dir {
                        return;
                    }
                    if id == changed {
                        for (child, data) in entries {
                            insert_tree(tree, old, Some(id), child, data.clone(), changed, entries);
                        }
                    } else {
                        for child in old.children(Some(id)) {
                            if let Some(data) = old.get(child) {
                                insert_tree(
                                    tree,
                                    old,
                                    Some(id),
                                    child,
                                    data.clone(),
                                    changed,
                                    entries,
                                );
                            }
                        }
                    }
                    tree.set_expanded(id, old.is_expanded(id));
                }
                let mut replacement = TreeModel::new().key("workspace-files-tree");
                for id in self.tree.children(None) {
                    if let Some(data) = self.tree.get(id) {
                        insert_tree(
                            &mut replacement,
                            &self.tree,
                            None,
                            id,
                            data.clone(),
                            parent,
                            &target_nodes,
                        );
                    }
                }
                if let Some(id) = ancestors.iter().find(|id| replacement.contains(id)) {
                    replacement.select(id);
                }
                self.tree = replacement;
            }
        }

        self.invalidated_folders_total += 1;
        self.notice = if truncated {
            Some("Showing a bounded folder list. Open a subfolder directly for more.".into())
        } else {
            (need == 0 && self.tree.parent(parent).is_none())
                .then(|| "This folder has no visible Markdown or text files.".into())
        };
        let visible = self.projection.visible_len();
        diag::log_event(
            "incremental_refresh",
            visible,
            0,
            self.projection.node_count(),
            1,
            self.coalescer.total_coalesced(),
            self.projection.global_generation(),
            if truncated { "truncated" } else { "applied" },
            elapsed_us,
        );
        true
    }

    /// Returns the single Files workspace visibility. Legacy states stored one
    /// bit per mode group (Preview vs Editor/Split); they migrate to visible
    /// only when both were visible, so a sidebar the user had hidden in either
    /// group never pops back open (#51).
    pub(crate) fn restore_workspace(&mut self, store: Store) -> bool {
        let value = store.value().clone();
        self.persistence_error =
            store.error().map(|error| format!("Could not read folder workspace: {error}"));
        use crate::diagnostics::{Event, Trace};
        Trace::default().emit(
            if self.persistence_error.is_some() {
                Event::WorkspaceReadFailed
            } else {
                Event::WorkspaceLoaded
            },
            value.roots.len() as u64,
        );
        self.store = store;
        let visibility = value.reading_visible && value.editing_visible;
        self.restore_cursor = value.selected;
        for root in value.roots {
            let (_, id, _) = self.projection.add_root(false, false);
            let title = scan::label(&root.path);
            self.pending_expanded
                .insert(root.path.clone(), root.expanded.into_iter().collect());
            self.tree.insert_branch(
                None,
                id,
                Node { path: root.path, title, dir: true, load: Load::Unseen },
            );
        }
        visibility
    }

    /// Mounts `<Documents>/Nomder` once, on a genuine first-ever launch.
    pub(crate) fn initialize_default_folder(
        &mut self,
        documents: Option<PathBuf>,
        visible: bool,
    ) -> bool {
        use crate::workspace::default_folder as default;
        let Some(state) = self.store.file().and_then(Path::parent).map(Path::to_owned) else {
            return false;
        };
        if self.store.error().is_some() {
            return false;
        }
        if default::marker_present(&state) {
            return false;
        }
        if self.store.existed() || self.root_count() > 0 {
            let _ = default::write_marker(&state);
            return false;
        }
        let Some(documents) = documents else { return false };
        let folder = default::default_folder(&documents);
        if let Err(error) = default::ensure_folder(&folder) {
            self.notice = Some(format!(
                "Could not create the default folder {}: {error}",
                folder.display()
            ));
            return false;
        }
        let path = std::fs::canonicalize(&folder).unwrap_or(folder);
        let (_, id, _) = self.projection.add_root(false, false);
        let title = scan::label(&path);
        self.pending_expanded
            .insert(path.clone(), std::iter::once(PathBuf::new()).collect());
        self.tree.insert_branch(
            None,
            id,
            Node { path, title, dir: true, load: Load::Unseen },
        );
        self.persist_workspace(visible, visible);
        if self.persistence_error.is_none() {
            let _ = default::write_marker(&state);
        }
        true
    }

    // Pending saved expansion is consumed only when the Files workspace is
    // visible and the containing branch is already loaded.
    pub(crate) fn resume_restore(&mut self, tx: &mut Tx) -> bool {
        if self.pending_expanded.values().all(|s| s.is_empty()) && self.restore_cursor.is_none() {
            return false;
        }
        let ids: Vec<String> =
            self.projection.visible_rows().iter().map(|r| r.id.clone()).collect();
        let mut changed = false;
        for id in ids {
            let Some(root) = self.root_path(&id) else { continue };
            let Some(node) = self.tree.get(&id) else { continue };
            let Ok(relative) = node.path.strip_prefix(&root) else { continue };
            let relative = relative.to_owned();
            if self.restore_cursor.as_ref().is_some_and(|(r, p)| r == &root && p == &relative) {
                self.tree.select(&id);
                self.restore_cursor = None;
                changed = true;
            }
            let Some(node) = self.tree.get(&id) else { continue };
            if !node.dir
                || !self.pending_expanded.get(&root).is_some_and(|p| p.contains(&relative))
            {
                continue;
            }
            match node.load {
                Load::Unseen if self.queued.len() < MAX_QUEUE && self.tree.len() < MAX_NODES => {
                    self.tree.set_expanded(&id, true);
                    self.expand(&id, tx);
                    changed = true;
                }
                Load::Loaded => {
                    if let Some(pending) = self.pending_expanded.get_mut(&root) {
                        pending.remove(&relative);
                    }
                    if !self.tree.is_expanded(&id) {
                        self.tree.set_expanded(&id, true);
                        self.projection.set_expanded(&id, true);
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        changed
    }

    pub(crate) fn persist_workspace(
        &mut self,
        reading_visible: bool,
        editing_visible: bool,
    ) -> bool {
        let mut roots = Vec::new();
        for id in self.tree.children(None) {
            let Some(root) = self.tree.get(id) else { continue };
            let path = root.path.clone();
            let mut expanded = self.pending_expanded.get(&path).cloned().unwrap_or_default();
            fn collect(
                tree: &TreeModel<Node>,
                id: &str,
                root: &Path,
                out: &mut BTreeSet<PathBuf>,
            ) {
                if tree.is_expanded(id) {
                    if let Some(n) = tree.get(id) {
                        if let Ok(rel) = n.path.strip_prefix(root) {
                            out.insert(rel.to_owned());
                        }
                    }
                }
                for child in tree.children(Some(id)) {
                    collect(tree, child, root, out);
                }
            }
            collect(&self.tree, id, &path, &mut expanded);
            roots.push(Root { path, expanded: expanded.into_iter().collect() });
        }
        let selected = self
            .tree
            .cursor()
            .and_then(|id| {
                let root = self.root_path(id)?;
                let relative = self.tree.get(id)?.path.strip_prefix(&root).ok()?.to_owned();
                Some((root, relative))
            })
            .or_else(|| self.restore_cursor.clone());
        let value = Snapshot { roots, selected, reading_visible, editing_visible };
        if self.store.value() == &value {
            return false;
        }
        let count = value.roots.len() as u64;
        use crate::diagnostics::{Event, Trace};
        if let Err(error) = self.store.save(value) {
            let message = format!("Workspace not saved: {error}");
            let changed = self.persistence_error.as_ref() != Some(&message);
            self.persistence_error = Some(message);
            if changed {
                Trace::default().emit(Event::WorkspaceSaveFailed, count);
            }
            return changed;
        }
        Trace::default().emit(Event::WorkspaceSaved, count);
        self.persistence_error.take().is_some()
    }
}
