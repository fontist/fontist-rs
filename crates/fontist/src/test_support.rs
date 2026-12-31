//! Test-only font byte builders: a minimal sfnt carrying an OS/2 table so
//! the weight tests can exercise fontisan-rs's OS/2 read without fixture
//! binaries, including multi-face TTC weights per face.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct TempFont {
    path: PathBuf,
}

impl TempFont {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFont {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub fn write_temp_font(label: &str, bytes: &[u8]) -> TempFont {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "fontist-rs-test-{}-{label}-{n}.ttf",
        std::process::id()
    ));
    std::fs::write(&path, bytes).expect("write temp font");
    TempFont { path }
}

/// One sfnt face with a single OS/2 table carrying `weight`.
pub fn sfnt_with_weight(weight: u16) -> Vec<u8> {
    let os2 = os2_table(weight);
    let mut out = Vec::new();
    out.extend(0x0001_0000u32.to_be_bytes());
    out.extend(1u16.to_be_bytes()); // numTables
    out.extend(16u16.to_be_bytes()); // searchRange
    out.extend(0u16.to_be_bytes()); // entrySelector
    out.extend(0u16.to_be_bytes()); // rangeShift
    out.extend(b"OS/2");
    out.extend(0u32.to_be_bytes()); // checksum
    out.extend(28u32.to_be_bytes()); // offset
    out.extend((os2.len() as u32).to_be_bytes());
    out.extend(os2);
    out
}

/// A TTC whose faces carry the given OS/2 weight classes.
pub fn ttc_with_weights(weights: &[u16]) -> Vec<u8> {
    let header = 12 + 4 * weights.len();
    let face_len = 12 + 16 + 78;
    let mut out = Vec::new();
    out.extend(b"ttcf");
    out.extend(1u16.to_be_bytes());
    out.extend(0u16.to_be_bytes());
    out.extend((weights.len() as u32).to_be_bytes());
    for i in 0..weights.len() {
        out.extend(((header + i * face_len) as u32).to_be_bytes());
    }
    for (i, weight) in weights.iter().enumerate() {
        let face_offset = header + i * face_len;
        let os2 = os2_table(*weight);
        out.extend(0x0001_0000u32.to_be_bytes());
        out.extend(1u16.to_be_bytes());
        out.extend(16u16.to_be_bytes());
        out.extend(0u16.to_be_bytes());
        out.extend(0u16.to_be_bytes());
        out.extend(b"OS/2");
        out.extend(0u32.to_be_bytes());
        out.extend(((face_offset + 28) as u32).to_be_bytes());
        out.extend((os2.len() as u32).to_be_bytes());
        out.extend(os2);
    }
    out
}

fn os2_table(weight: u16) -> Vec<u8> {
    let mut table = Vec::with_capacity(78);
    table.extend(0u16.to_be_bytes()); // version
    table.extend(0i16.to_be_bytes()); // xAvgCharWidth
    table.extend(weight.to_be_bytes()); // usWeightClass
    table.extend(5u16.to_be_bytes()); // usWidthClass
    table.extend(0u16.to_be_bytes()); // fsType
    for _ in 0..10 {
        table.extend(0i16.to_be_bytes()); // sub/superscript, strikeout
    }
    table.extend(0i16.to_be_bytes()); // sFamilyClass
    table.extend([0u8; 10]); // panose
    for _ in 0..4 {
        table.extend(0u32.to_be_bytes()); // ulUnicodeRange
    }
    table.extend(*b"NONE"); // achVendID
    table.extend(0u16.to_be_bytes()); // fsSelection
    table.extend(0u16.to_be_bytes()); // usFirstCharIndex
    table.extend(0u16.to_be_bytes()); // usLastCharIndex
    table.extend(0i16.to_be_bytes()); // sTypoAscender
    table.extend(0i16.to_be_bytes()); // sTypoDescender
    table.extend(0i16.to_be_bytes()); // sTypoLineGap
    table.extend(0u16.to_be_bytes()); // usWinAscent
    table.extend(0u16.to_be_bytes()); // usWinDescent
    debug_assert_eq!(table.len(), 78);
    table
}
