use super::fs;
use std::path::Path;
/// Holding the open object prevents recycled file IDs and identifies replacement by rename.
/// Reuse the same physical identity and regular-file rules as the existing safe tab Rename.
pub(crate) struct HistorySource(fs::Source);
impl HistorySource {
    pub(crate) fn open(path: &Path) -> std::io::Result<Self> {
        let guard = Self(fs::Source::begin(path)?);
        guard.writable()?;
        Ok(guard)
    }
    fn writable(&self) -> std::io::Result<()> {
        let m = std::fs::symlink_metadata(&self.0.path)?;
        if !m.is_file() || m.permissions().readonly() {
            return Err(std::io::Error::other("The original is not a writable regular file."));
        }
        Ok(())
    }
    pub(crate) fn verify(&self, baseline: &[u8]) -> std::io::Result<()> {
        self.writable()?;
        if !fs::observed(&self.0.path, self.0.physical_id(), baseline)? {
            return Err(std::io::Error::other("The original changed on disk. No restore was applied."));
        }
        Ok(())
    }
}
