// SPDX-License-Identifier: GPL-3.0-only
//! The WAV (RIFF) format of lossless recordings (WavFormat.kt): 16-bit little-endian PCM. Reads
//! where the samples are, writes a 44-byte header, and repairs the header of a recording that was
//! cut off (GStreamer's wavenc only writes the sizes when the recording ends).

use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

pub const HEADER_BYTES: usize = 44;
/// RIFF sizes are 32-bit: stop a little before 4 GiB.
pub const MAX_DATA_BYTES: u64 = 0xFFFF_FFFF - HEADER_BYTES as u64 - 1024 * 1024;

/// A 44-byte header for [data] bytes of 16-bit PCM at [rate] Hz with [channels] channels.
pub fn header(rate: u32, channels: u16, data: u64) -> [u8; HEADER_BYTES] {
    let data = data.min(MAX_DATA_BYTES + 1024 * 1024) as u32;
    let block = channels * 2;
    let mut b = [0u8; HEADER_BYTES];
    b[0..4].copy_from_slice(b"RIFF");
    b[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    b[8..12].copy_from_slice(b"WAVE");
    b[12..16].copy_from_slice(b"fmt ");
    b[16..20].copy_from_slice(&16u32.to_le_bytes());
    b[20..22].copy_from_slice(&1u16.to_le_bytes());
    b[22..24].copy_from_slice(&channels.to_le_bytes());
    b[24..28].copy_from_slice(&rate.to_le_bytes());
    b[28..32].copy_from_slice(&(rate * block as u32).to_le_bytes());
    b[32..34].copy_from_slice(&block.to_le_bytes());
    b[34..36].copy_from_slice(&16u16.to_le_bytes());
    b[36..40].copy_from_slice(b"data");
    b[40..44].copy_from_slice(&data.to_le_bytes());
    b
}

/// Where the PCM data is: offset, length, sample rate, channels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub data_offset: u64,
    pub data_bytes: u64,
    pub rate: u32,
    pub channels: u16,
    /// Where the data chunk's size field is.
    pub size_field: u64,
}

impl Layout {
    pub fn frame_bytes(&self) -> u64 {
        (self.channels as u64 * 2).max(1)
    }
    pub fn bytes_per_ms(&self) -> f64 {
        self.rate as f64 * self.frame_bytes() as f64 / 1000.0
    }
}

/// Reads the chunks of a 16-bit PCM WAV file ([head]: its first bytes, [file_len]: its size). The data
/// length comes from the file size when the header says 0 or more than is there (cut off).
pub fn layout(head: &[u8], file_len: u64) -> Option<Layout> {
    let s = |at: usize| head.get(at..at + 4);
    let u32_at = |at: usize| head.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as u64);
    let u16_at = |at: usize| head.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    if s(0)? != b"RIFF" || s(8)? != b"WAVE" {
        return None;
    }
    let mut at = 12usize;
    let (mut rate, mut channels, mut bits, mut format) = (0u32, 0u16, 0u16, 0u16);
    while at + 8 <= head.len() {
        let id = s(at)?;
        let size = u32_at(at + 4)?;
        if id == b"fmt " && at + 24 <= head.len() {
            format = u16_at(at + 8)?;
            channels = u16_at(at + 10)?;
            rate = u32_at(at + 12)? as u32;
            bits = u16_at(at + 22)?;
        } else if id == b"data" {
            if format != 1 || bits != 16 || !(1..=2).contains(&channels) || rate == 0 {
                return None;
            }
            let offset = (at + 8) as u64;
            let there = file_len.saturating_sub(offset);
            let frame = channels as u64 * 2;
            let mut len = if size == 0 || size == 0xFFFF_FFFF || size > there { there } else { size };
            len -= len % frame;
            return Some(Layout { data_offset: offset, data_bytes: len, rate, channels, size_field: (at + 4) as u64 });
        }
        if size > head.len() as u64 {
            break;
        }
        at += 8 + size as usize + (size % 2) as usize;
    }
    None
}

pub fn read_layout(f: &Path) -> Option<Layout> {
    let mut file = std::fs::File::open(f).ok()?;
    let len = file.metadata().ok()?.len();
    let mut head = vec![0u8; 4096.min(len as usize)];
    file.read_exact(&mut head).ok()?;
    layout(&head, len)
}

/// Puts the right sizes in the header of a WAV file that was cut off while recording.
pub fn repair(f: &Path) -> bool {
    let Some(l) = read_layout(f) else { return false };
    let Ok(mut file) = std::fs::OpenOptions::new().read(true).write(true).open(f) else { return false };
    let riff = (l.data_offset + l.data_bytes - 8).min(0xFFFF_FFFF) as u32;
    let ok = file.seek(SeekFrom::Start(4)).is_ok()
        && file.write_all(&riff.to_le_bytes()).is_ok()
        && file.seek(SeekFrom::Start(l.size_field)).is_ok()
        && file.write_all(&(l.data_bytes.min(0xFFFF_FFFF) as u32).to_le_bytes()).is_ok();
    ok && file.sync_all().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_layout() {
        let h = header(48_000, 2, 19_200);
        let l = layout(&h, 44 + 19_200).unwrap();
        assert_eq!(l, Layout { data_offset: 44, data_bytes: 19_200, rate: 48_000, channels: 2, size_field: 40 });
        assert_eq!(l.bytes_per_ms(), 192.0);
        // Cut off: the header says 0, the file has more (an odd byte is dropped).
        let h0 = header(48_000, 1, 0);
        assert_eq!(layout(&h0, 44 + 1001).unwrap().data_bytes, 1000);
        assert!(layout(b"RIFX0000WAVE", 100).is_none());
    }

    #[test]
    fn repair_file() {
        let dir = std::env::temp_dir().join(format!("rc-wav-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.wav");
        let mut bytes = header(16_000, 1, 0).to_vec();
        bytes.extend(vec![0u8; 3200]);
        std::fs::write(&f, &bytes).unwrap();
        assert!(repair(&f));
        let l = read_layout(&f).unwrap();
        assert_eq!(l.data_bytes, 3200);
        let b = std::fs::read(&f).unwrap();
        assert_eq!(u32::from_le_bytes([b[40], b[41], b[42], b[43]]), 3200);
        assert_eq!(u32::from_le_bytes([b[4], b[5], b[6], b[7]]), 3236);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
