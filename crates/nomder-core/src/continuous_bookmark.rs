//! Bounded, revision-scoped location for the optional read-only viewport.
//! Not the legacy editable anchor; not a promise that a Range is editable.
use crate::disk_pages::MAX_DISK_BYTES;

pub const WIRE_BYTES: usize = 57;
const VERSION: u8 = 1;
const MAX_LOCAL_Q: i32 = 2_097_152;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Revision {
    pub(crate) file_len: u64,
    pub(crate) modified_ns: u64,
    pub(crate) device: u64,
    pub(crate) inode: u64,
    pub(crate) change_seconds: i64,
    pub(crate) change_nanos: u32,
}

impl Revision {
    fn valid(self) -> bool {
        (1..=MAX_DISK_BYTES).contains(&self.file_len)
            && self.modified_ns != 0
            && self.inode != 0
            && self.change_nanos < 1_000_000_000
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Bookmark {
    revision: Revision,
    byte: u64,
    local_q: i32,
}

impl Bookmark {
    pub fn new(revision: Revision, byte: u64, local_offset: f32) -> Option<Self> {
        let q = (local_offset * 4.).round();
        if !q.is_finite() || q.abs() > MAX_LOCAL_Q as f32 {
            return None;
        }
        Self { revision, byte, local_q: q as i32 }.checked()
    }

    fn checked(self) -> Option<Self> {
        (self.revision.valid()
            && self.byte < self.revision.file_len
            && (-MAX_LOCAL_Q..=MAX_LOCAL_Q).contains(&self.local_q))
            .then_some(self)
    }

    pub fn byte(self) -> u64 { self.byte }
    pub fn local_offset(self) -> f32 { self.local_q as f32 / 4. }

    pub fn matches(self, opened_revision: Option<Revision>) -> bool {
        opened_revision == Some(self.revision)
    }

    pub fn encode(self) -> [u8; WIRE_BYTES] {
        let mut next = [0; WIRE_BYTES];
        next[0] = VERSION;
        next[1..9].copy_from_slice(&self.revision.file_len.to_le_bytes());
        next[9..17].copy_from_slice(&self.revision.modified_ns.to_le_bytes());
        next[17..25].copy_from_slice(&self.revision.device.to_le_bytes());
        next[25..33].copy_from_slice(&self.revision.inode.to_le_bytes());
        next[33..41].copy_from_slice(&self.revision.change_seconds.to_le_bytes());
        next[41..45].copy_from_slice(&self.revision.change_nanos.to_le_bytes());
        next[45..53].copy_from_slice(&self.byte.to_le_bytes());
        next[53..57].copy_from_slice(&self.local_q.to_le_bytes());
        next
    }

    pub fn decode(raw: &[u8]) -> Option<Self> {
        if raw.len() != WIRE_BYTES || raw[0] != VERSION { return None; }
        let revision = Revision {
            file_len: u64::from_le_bytes(raw[1..9].try_into().ok()?),
            modified_ns: u64::from_le_bytes(raw[9..17].try_into().ok()?),
            device: u64::from_le_bytes(raw[17..25].try_into().ok()?),
            inode: u64::from_le_bytes(raw[25..33].try_into().ok()?),
            change_seconds: i64::from_le_bytes(raw[33..41].try_into().ok()?),
            change_nanos: u32::from_le_bytes(raw[41..45].try_into().ok()?),
        };
        Self {
            revision,
            byte: u64::from_le_bytes(raw[45..53].try_into().ok()?),
            local_q: i32::from_le_bytes(raw[53..57].try_into().ok()?),
        }.checked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn revision() -> Revision {
        Revision {
            file_len: 64 * 1024 * 1024,
            modified_ns: 123,
            device: 1,
            inode: 2,
            change_seconds: 14,
            change_nanos: 10,
        }
    }

    #[test]
    fn disk_position_beyond_editor_cap_roundtrips_and_rejects_changed_identity() {
        let base = revision();
        let saved = Bookmark::new(base, 43 * 1024 * 1024, -12.25).unwrap();
        let stored = Bookmark::decode(&saved.encode()).unwrap();
        assert_eq!(stored, saved);
        assert_eq!(stored.local_offset(), -12.25);
        assert!(stored.matches(Some(base)));
        assert!(!stored.matches(Some(Revision { inode: 3, ..base })));
        assert!(!stored.matches(Some(Revision { change_seconds: 15, ..base })));
        assert!(!stored.matches(None));
    }

    #[test]
    fn malformed_positions_cannot_become_snapshots() {
        let base = revision();
        assert!(Bookmark::new(base, base.file_len, 0.).is_none());
        assert!(Bookmark::new(base, 1, f32::INFINITY).is_none());
        assert!(Bookmark::new(base, 1, -1e8).is_none());
        let mut raw = Bookmark::new(base, 0, 0.).unwrap().encode();
        assert!(Bookmark::decode(&raw[..WIRE_BYTES-1]).is_none());
        raw[45..53].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(Bookmark::decode(&raw).is_none());
    }
}
