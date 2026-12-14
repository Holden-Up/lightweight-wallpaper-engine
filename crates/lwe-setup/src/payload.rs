//! The installer's payload: the files to install, in one compressed blob.
//! Packed by `build.rs` (which includes this file), unpacked by the installer.
//!
//! Layout before compression: `u32 count`, then per file `u16 name length`,
//! the UTF-8 name (`/`-separated, relative), `u64 size`, the bytes.

#![allow(dead_code)] // build.rs uses only `pack`, the installer only `unpack`

#[derive(Debug)]
pub struct Entry {
    pub name: String,
    pub data: Vec<u8>,
}

pub fn pack(entries: &[Entry]) -> Vec<u8> {
    let mut raw = Vec::new();
    raw.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    for e in entries {
        raw.extend_from_slice(&(e.name.len() as u16).to_le_bytes());
        raw.extend_from_slice(e.name.as_bytes());
        raw.extend_from_slice(&(e.data.len() as u64).to_le_bytes());
        raw.extend_from_slice(&e.data);
    }
    miniz_oxide::deflate::compress_to_vec(&raw, 9)
}

/// A name that stays inside the install folder: relative, no `..`, no drive.
pub fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['\\', ':'])
        && !name.starts_with('/')
        && name.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
}

pub fn unpack(blob: &[u8]) -> Result<Vec<Entry>, String> {
    let raw = miniz_oxide::inflate::decompress_to_vec(blob).map_err(|e| format!("payload is corrupt ({e:?})"))?;
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8], String> {
        let s = raw.get(at..at + n).ok_or("payload is truncated")?;
        at += n;
        Ok(s)
    };
    let count = u32::from_le_bytes(take(4)?.try_into().unwrap());
    let mut out = Vec::new();
    for _ in 0..count {
        let len = u16::from_le_bytes(take(2)?.try_into().unwrap()) as usize;
        let name = String::from_utf8(take(len)?.to_vec()).map_err(|_| "bad file name in payload")?;
        if !safe_name(&name) {
            return Err(format!("unsafe file name in payload: {name:?}"));
        }
        let size = u64::from_le_bytes(take(8)?.try_into().unwrap()) as usize;
        out.push(Entry { name, data: take(size)?.to_vec() });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let entries = vec![
            Entry { name: "a.exe".into(), data: vec![1, 2, 3] },
            Entry { name: "widgets/clock/widget.luau".into(), data: b"function draw(g) end".to_vec() },
            Entry { name: "empty".into(), data: vec![] },
        ];
        let back = unpack(&pack(&entries)).unwrap();
        assert_eq!(back.len(), 3);
        assert_eq!(back[1].name, "widgets/clock/widget.luau");
        assert_eq!(back[1].data, entries[1].data);
        assert!(back[2].data.is_empty());
    }

    #[test]
    fn rejects_bad_names_and_data() {
        for bad in ["../x", "a/../../x", "/abs", "C:/x", "a\\b", "", "a//b", "./a"] {
            assert!(!safe_name(bad), "{bad}");
            assert!(unpack(&pack(&[Entry { name: bad.into(), data: vec![] }])).is_err(), "{bad}");
        }
        assert!(unpack(b"not deflate at all").is_err());
        let mut blob = pack(&[Entry { name: "a".into(), data: vec![0; 100] }]);
        let raw = miniz_oxide::inflate::decompress_to_vec(&blob).unwrap();
        blob = miniz_oxide::deflate::compress_to_vec(&raw[..raw.len() - 10], 1);
        assert!(unpack(&blob).unwrap_err().contains("truncated"));
    }
}
