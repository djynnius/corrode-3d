//! Reading `.usdz`, which is a zip file with a USD file first in it.

use std::collections::BTreeMap;

/// The files in a zip, with the first one's name.
#[derive(Debug, Default)]
pub struct Archive {
    pub first: String,
    files: BTreeMap<String, Vec<u8>>,
}

/// The most one file may unpack to, against files made to fill memory.
const MAX_UNPACKED: usize = 1 << 30;

impl Archive {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let damaged = || "the .usdz file is damaged or cut short".to_owned();
        let half = |at: usize| -> Option<usize> {
            let bytes = bytes.get(at..at.checked_add(2)?)?;
            Some(usize::from(u16::from_le_bytes(bytes.try_into().ok()?)))
        };
        let word = |at: usize| -> Option<usize> {
            let bytes = bytes.get(at..at.checked_add(4)?)?;
            usize::try_from(u32::from_le_bytes(bytes.try_into().ok()?)).ok()
        };
        // The list of contents is found from a record at the very end.
        let end = bytes
            .windows(4)
            .rposition(|window| window == b"PK\x05\x06")
            .ok_or_else(damaged)?;
        let count = half(end + 10).ok_or_else(damaged)?;
        let mut at = word(end + 16).ok_or_else(damaged)?;

        let mut archive = Self::default();
        let mut earliest = usize::MAX;
        for _ in 0..count {
            let entry = || -> Option<(String, usize, usize, usize, usize, usize)> {
                if word(at)? != 0x0201_4b50 {
                    return None;
                }
                let (method, packed, unpacked) = (half(at + 10)?, word(at + 20)?, word(at + 24)?);
                let (name, extra, note) = (half(at + 28)?, half(at + 30)?, half(at + 32)?);
                let start = word(at + 42)?;
                let text = bytes.get(at + 46..at + 46 + name)?;
                let next = at + 46 + name + extra + note;
                let name = String::from_utf8_lossy(text).into_owned();
                Some((name, method, packed, unpacked, start, next))
            };
            let (name, method, packed, unpacked, start, next) = entry().ok_or_else(damaged)?;
            at = next;
            if name.ends_with('/') {
                continue;
            }
            let content = || -> Option<&[u8]> {
                let from = start + 30 + half(start + 26)? + half(start + 28)?;
                bytes.get(from..from.checked_add(packed)?)
            };
            let content = content().ok_or_else(damaged)?;
            let content = match method {
                0 => content.to_vec(),
                8 if unpacked <= MAX_UNPACKED => {
                    miniz_oxide::inflate::decompress_to_vec_with_limit(content, unpacked)
                        .map_err(|_| damaged())?
                }
                _ => return Err(format!("{name} is packed in a way that is not supported")),
            };
            if start < earliest {
                earliest = start;
                archive.first.clone_from(&name);
            }
            archive.files.insert(name, content);
        }
        if archive.files.is_empty() {
            return Err("the .usdz file is empty".into());
        }
        Ok(archive)
    }

    pub fn file(&self, name: &str) -> Option<&[u8]> {
        self.files.get(name).map(Vec::as_slice)
    }
}
