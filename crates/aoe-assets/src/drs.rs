use std::collections::HashMap;
use std::fs;
use std::path::Path;

pub const EXT_SLP: [u8; 4] = *b" pls";
pub const EXT_BINA: [u8; 4] = *b"anib";
pub const EXT_WAV: [u8; 4] = *b" vaw";
pub const EXT_SHP: [u8; 4] = *b" phs";

#[derive(Debug, Clone)]
pub struct DrsTable {
    pub ext: [u8; 4],
    pub offset: u32,
    pub num_files: u32,
}

#[derive(Debug, Clone)]
pub struct DrsArchive {
    data: Vec<u8>,
    entries: HashMap<([u8; 4], u32), (usize, usize)>,
}

impl DrsArchive {
    /// Loads and indexes a Genie Engine `.drs` archive from disk.
    pub fn load_file(path: &Path) -> Result<Self, String> {
        let data = fs::read(path)
            .map_err(|e| format!("Failed to read DRS file {}: {e}", path.display()))?;
        Self::from_bytes(data)
    }

    /// Parses and indexes a Genie Engine `.drs` archive from raw bytes.
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, String> {
        if data.len() < 64 {
            return Err("DRS archive shorter than 64-byte header".to_string());
        }
        let num_tables = read_u32_le(&data, 56)? as usize;
        let tables_end = 64usize
            .checked_add(num_tables * 12)
            .ok_or("DRS table count overflow")?;
        if data.len() < tables_end {
            return Err("DRS archive truncated in table headers".to_string());
        }

        let mut tables = Vec::with_capacity(num_tables);
        for i in 0..num_tables {
            let off = 64 + i * 12;
            let ext: [u8; 4] = data[off..off + 4].try_into().unwrap();
            let table_offset = read_u32_le(&data, off + 4)?;
            let num_files = read_u32_le(&data, off + 8)?;
            tables.push(DrsTable {
                ext,
                offset: table_offset,
                num_files,
            });
        }

        let mut entries = HashMap::new();
        for tbl in tables {
            let start = tbl.offset as usize;
            let count = tbl.num_files as usize;
            let end = start
                .checked_add(count * 12)
                .ok_or("DRS file entry table overflow")?;
            if data.len() < end {
                return Err("DRS archive truncated in file entry table".to_string());
            }
            for i in 0..count {
                let off = start + i * 12;
                let file_id = read_u32_le(&data, off)?;
                let file_offset = read_u32_le(&data, off + 4)? as usize;
                let file_size = read_u32_le(&data, off + 8)? as usize;
                if file_offset.checked_add(file_size).is_some_and(|e| e <= data.len()) {
                    entries.insert((tbl.ext, file_id), (file_offset, file_size));
                }
            }
        }

        Ok(Self { data, entries })
    }

    /// Returns the raw resource payload for `(ext, id)`, if present.
    pub fn get(&self, ext: [u8; 4], id: u32) -> Option<&[u8]> {
        let &(off, len) = self.entries.get(&(ext, id))?;
        self.data.get(off..off + len)
    }

    /// Returns raw SLP sprite bytes for `id`.
    pub fn get_slp(&self, id: u32) -> Option<&[u8]> {
        self.get(EXT_SLP, id)
    }

    /// Returns raw BINA resource bytes (such as `JASC-PAL` palettes) for `id`.
    pub fn get_bina(&self, id: u32) -> Option<&[u8]> {
        self.get(EXT_BINA, id)
    }

    /// Returns the number of indexed entries across all tables.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Lists all resource IDs matching a given 4-byte reversed extension.
    pub fn ids_for_ext(&self, ext: [u8; 4]) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .entries
            .keys()
            .filter_map(|&(k_ext, id)| if k_ext == ext { Some(id) } else { None })
            .collect();
        ids.sort_unstable();
        ids
    }
}

#[inline]
fn read_u32_le(data: &[u8], offset: usize) -> Result<u32, String> {
    let bytes: [u8; 4] = data
        .get(offset..offset + 4)
        .ok_or_else(|| format!("Unexpected EOF reading u32 at {offset}"))?
        .try_into()
        .unwrap();
    Ok(u32::from_le_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synthetic_drs() {
        let mut buf = vec![0u8; 64];
        buf[..20].copy_from_slice(b"Copyright Ensemble\0\0");
        buf[40..44].copy_from_slice(b"1.00");
        buf[44..49].copy_from_slice(b"tribe");
        buf[56..60].copy_from_slice(&1u32.to_le_bytes()); // 1 table
        buf[60..64].copy_from_slice(&88u32.to_le_bytes()); // first file offset

        // Table header at 64..76
        buf.extend_from_slice(&EXT_SLP);
        buf.extend_from_slice(&76u32.to_le_bytes()); // table offset
        buf.extend_from_slice(&1u32.to_le_bytes()); // 1 file

        // File entry at 76..88
        buf.extend_from_slice(&15001u32.to_le_bytes());
        buf.extend_from_slice(&88u32.to_le_bytes());
        buf.extend_from_slice(&4u32.to_le_bytes());

        // Payload at 88..92
        buf.extend_from_slice(b"2.0N");

        let drs = DrsArchive::from_bytes(buf).expect("valid synthetic DRS");
        assert_eq!(drs.len(), 1);
        assert_eq!(drs.get_slp(15001), Some(&b"2.0N"[..]));
        assert_eq!(drs.get_slp(999), None);
    }
}
