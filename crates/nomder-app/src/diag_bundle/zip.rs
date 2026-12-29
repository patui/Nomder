//! Minimal stored-only PKZIP writer for the diagnostic bundle (#204).
//!
//! Entries are stored without compression and without ZIP64 records: the bundle is capped far
//! below 4 GiB and below 65 535 entries. Entry times are the fixed DOS epoch, so the archive
//! itself does not reveal the local time zone; the report carries a UTC timestamp instead.

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
/// General-purpose flag bit 11: names are UTF-8.
const UTF8: u16 = 0x0800;
/// 1980-01-01 00:00:00 in DOS date/time fields.
const DOS_TIME: u16 = 0;
const DOS_DATE: u16 = (1 << 5) | 1;
const VERSION: u16 = 20;

static CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
};

pub(crate) fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0u32, |c, &b| CRC_TABLE[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8))
}

#[derive(Default)]
pub(crate) struct ZipWriter {
    body: Vec<u8>,
    central: Vec<u8>,
    entries: u16,
}

fn u16le(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn u32le(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

impl ZipWriter {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Bytes the archive would have if finished after adding an entry of this size.
    pub(crate) fn projected(&self, name: &str, data_len: usize) -> usize {
        self.finished_len() + 30 + 46 + 2 * name.len() + data_len
    }

    /// Bytes of the archive if finished now.
    pub(crate) fn finished_len(&self) -> usize {
        self.body.len() + self.central.len() + 22
    }

    pub(crate) fn add(&mut self, name: &str, data: &[u8]) {
        let offset = self.body.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        let name_len = name.len() as u16;
        let b = &mut self.body;
        u32le(b, LOCAL);
        u16le(b, VERSION);
        u16le(b, UTF8);
        u16le(b, 0);
        u16le(b, DOS_TIME);
        u16le(b, DOS_DATE);
        u32le(b, crc);
        u32le(b, size);
        u32le(b, size);
        u16le(b, name_len);
        u16le(b, 0);
        b.extend_from_slice(name.as_bytes());
        b.extend_from_slice(data);
        let c = &mut self.central;
        u32le(c, CENTRAL);
        u16le(c, VERSION);
        u16le(c, VERSION);
        u16le(c, UTF8);
        u16le(c, 0);
        u16le(c, DOS_TIME);
        u16le(c, DOS_DATE);
        u32le(c, crc);
        u32le(c, size);
        u32le(c, size);
        u16le(c, name_len);
        u16le(c, 0);
        u16le(c, 0);
        u16le(c, 0);
        u16le(c, 0);
        u32le(c, 0);
        u32le(c, offset);
        c.extend_from_slice(name.as_bytes());
        self.entries += 1;
    }

    pub(crate) fn finish(mut self) -> Vec<u8> {
        let offset = self.body.len() as u32;
        let size = self.central.len() as u32;
        self.body.append(&mut self.central);
        let b = &mut self.body;
        u32le(b, END);
        u16le(b, 0);
        u16le(b, 0);
        u16le(b, self.entries);
        u16le(b, self.entries);
        u32le(b, size);
        u32le(b, offset);
        u16le(b, 0);
        self.body
    }
}
