use super::State;

impl State {
    /// Move a tab to the boundary between pinned and ordinary tabs. Preserve
    /// the active document even if an inactive tab moves across it.
    pub(crate) fn set_tab_pinned(&mut self, id: u64, pinned: bool) -> bool {
        let Some(from) = self.docs.iter().position(|d| d.id == id) else {
            return false;
        };
        if self.docs[from].pinned == pinned {
            return false;
        }
        let active = self.docs[self.active].id;
        let mut doc = self.docs.remove(from);
        let boundary = self.docs.partition_point(|d| d.pinned);
        doc.pinned = pinned;
        self.docs.insert(boundary, doc);
        self.active = self.docs.iter().position(|d| d.id == active).unwrap();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::State;
    use crate::workspace::Document;

    #[test]
    fn pin_group_is_stable_and_keeps_previously_active_document() {
        let mut s = State::default();
        for id in 1..5 {
            s.docs.push(Document::new(id, None, "".into(), None, 0));
        }
        s.active = 2;
        let ids = |s: &State| s.docs.iter().map(|d| d.id).collect::<Vec<_>>();
        assert!(s.set_tab_pinned(4, true));
        assert!(s.set_tab_pinned(1, true));
        assert_eq!(ids(&s), [4, 1, 0, 2, 3]);
        assert_eq!(s.docs.partition_point(|d| d.pinned), 2);
        assert!(!s.move_tab(4, 4));
        assert!(!s.move_tab(3, 0));
        assert!(!s.set_tab_pinned(4, true));
        assert!(!s.set_tab_pinned(99, true));
        assert!(s.set_tab_pinned(4, false));
        assert_eq!(ids(&s), [1, 4, 0, 2, 3]);
        assert_eq!(s.docs.partition_point(|d| d.pinned), 1);
        assert_eq!(s.docs[s.active].id, 2);
        assert!(s.set_tab_pinned(2, true));
        assert_eq!(s.docs[s.active].id, 2);
        assert_eq!(s.active, 1);
    }

    #[test]
    fn session_roundtrips_pins_order_and_active_and_new_files_stay_unpinned() {
        use nomder_core::session::Session;
        use std::{fs, path::PathBuf};
        let dir = std::env::temp_dir().join(format!("nomder-pin-session-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let paths: Vec<PathBuf> = ["甲.md", "乙.md", "丙.md", "丁.md"]
            .into_iter()
            .map(|name| {
                let path = dir.join(name);
                fs::write(&path, "# fixture").unwrap();
                path.canonicalize().unwrap()
            })
            .collect();
        let session_file = dir.join("open-tabs");
        let mut s = State {
            session: Session::load(session_file.clone()),
            ..State::default()
        };
        s.open(&paths[..3]);
        let second = s.docs[2].id;
        let third = s.docs[3].id;
        assert!(s.set_tab_pinned(third, true));
        assert!(s.set_tab_pinned(second, true));
        s.persist_session();

        let mut s = State {
            session: Session::load(session_file),
            ..State::default()
        };
        s.restore_session();
        assert_eq!(
            s.docs
                .iter()
                .map(|d| d.path.as_ref().unwrap())
                .collect::<Vec<_>>(),
            [&paths[2], &paths[1], &paths[0]]
        );
        assert_eq!(s.docs.partition_point(|d| d.pinned), 2);
        assert_eq!(s.docs[s.active].path.as_ref(), Some(&paths[2]));
        s.open(&paths[3..]);
        assert_eq!(s.docs.last().unwrap().path.as_ref(), Some(&paths[3]));
        assert!(!s.docs.last().unwrap().pinned);
        let _ = fs::remove_dir_all(dir);
    }
}
