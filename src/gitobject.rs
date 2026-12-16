//! Reads objects from a Git repository: loose objects and packs, with
//! deltas. Only reading; nothing is written and nothing is verified beyond
//! what reading needs. Used to compare the index with the last commit, so
//! that staged but uncommitted changes are seen.
//!
//! References: <https://git-scm.com/docs/pack-format>, RFC 1950 and 1951.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// An object larger than this is not read.
const MAX_OBJECT_BYTES: usize = 256 * 1024 * 1024;
/// Delta chains longer than this are not followed.
const MAX_DELTA_DEPTH: usize = 128;
/// Bytes of resolved objects kept for reuse as delta bases.
const CACHE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Commit,
    Tree,
    Blob,
    Tag,
}

struct Pack {
    pack: PathBuf,
    /// Sorted object names and their offsets in the pack.
    names: Vec<[u8; 20]>,
    offsets: Vec<u64>,
}

pub struct Store {
    folders: Vec<PathBuf>,
    packs: Vec<Pack>,
    cache: HashMap<(usize, u64), (Kind, Vec<u8>)>,
    cached_bytes: usize,
}

impl Store {
    /// Opens the object store of a Git folder, with its alternates.
    pub fn open(common_dir: &Path) -> Store {
        let primary = common_dir.join("objects");
        let mut folders = vec![primary.clone()];
        if let Ok(alternates) = fs::read_to_string(primary.join("info").join("alternates")) {
            for line in alternates
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty() && !line.starts_with('#'))
            {
                let folder = PathBuf::from(line.replace('/', "\\"));
                folders.push(if folder.is_absolute() {
                    folder
                } else {
                    primary.join(folder)
                });
            }
        }
        let mut packs = Vec::new();
        for folder in &folders {
            let Ok(reader) = fs::read_dir(folder.join("pack")) else {
                continue;
            };
            for entry in reader.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|extension| extension == "idx")
                    && let Some(pack) = read_index(&path)
                {
                    packs.push(pack);
                }
            }
        }
        Store {
            folders,
            packs,
            cache: HashMap::new(),
            cached_bytes: 0,
        }
    }

    /// Reads one object by its 40-character name.
    pub fn read(&mut self, name: &str) -> Option<(Kind, Vec<u8>)> {
        let binary = from_hex(name)?;
        for folder in &self.folders {
            let loose = folder.join(&name[..2]).join(&name[2..]);
            if let Ok(compressed) = fs::read(&loose) {
                let data = inflate(&compressed, MAX_OBJECT_BYTES)?;
                let space = data.iter().position(|byte| *byte == b' ')?;
                let nul = data.iter().position(|byte| *byte == 0)?;
                let kind = match &data[..space] {
                    b"commit" => Kind::Commit,
                    b"tree" => Kind::Tree,
                    b"blob" => Kind::Blob,
                    b"tag" => Kind::Tag,
                    _ => return None,
                };
                return Some((kind, data[nul + 1..].to_vec()));
            }
        }
        let (pack, offset) = self.locate(&binary)?;
        self.read_packed(pack, offset, 0)
    }

    fn locate(&self, name: &[u8; 20]) -> Option<(usize, u64)> {
        self.packs.iter().enumerate().find_map(|(index, pack)| {
            pack.names
                .binary_search(name)
                .ok()
                .map(|position| (index, pack.offsets[position]))
        })
    }

    fn read_packed(&mut self, pack: usize, offset: u64, depth: usize) -> Option<(Kind, Vec<u8>)> {
        if depth > MAX_DELTA_DEPTH {
            return None;
        }
        if let Some(found) = self.cache.get(&(pack, offset)) {
            return Some(found.clone());
        }
        let mut file = File::open(&self.packs[pack].pack).ok()?;
        let length = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(offset)).ok()?;
        let mut header = [0_u8; 32];
        let available = usize::try_from((length - offset).min(32)).ok()?;
        file.read_exact(&mut header[..available]).ok()?;

        let mut at = 0;
        let mut byte = header[at];
        at += 1;
        let kind_code = (byte >> 4) & 7;
        let mut size = u64::from(byte & 0x0f);
        let mut shift = 4;
        while byte & 0x80 != 0 {
            byte = *header.get(at)?;
            at += 1;
            size |= u64::from(byte & 0x7f) << shift;
            shift += 7;
        }
        let size = usize::try_from(size)
            .ok()
            .filter(|size| *size <= MAX_OBJECT_BYTES)?;
        let mut base: Option<(usize, u64)> = None;
        match kind_code {
            6 => {
                byte = *header.get(at)?;
                at += 1;
                let mut back = u64::from(byte & 0x7f);
                while byte & 0x80 != 0 {
                    byte = *header.get(at)?;
                    at += 1;
                    back = ((back + 1) << 7) | u64::from(byte & 0x7f);
                }
                base = Some((pack, offset.checked_sub(back)?));
            }
            7 => {
                let name: [u8; 20] = header.get(at..at + 20)?.try_into().ok()?;
                at += 20;
                base = Some(self.locate(&name)?);
            }
            _ => {}
        }
        // A deflate stream is never much longer than what it holds.
        let bound = size + size / 16_000 * 5 + 64;
        let start = offset + at as u64;
        let take = usize::try_from((length.saturating_sub(start)).min(bound as u64)).ok()?;
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut compressed = vec![0_u8; take];
        file.read_exact(&mut compressed).ok()?;
        let data = inflate(&compressed, size)?;

        let result = match (kind_code, base) {
            (1, _) => (Kind::Commit, data),
            (2, _) => (Kind::Tree, data),
            (3, _) => (Kind::Blob, data),
            (4, _) => (Kind::Tag, data),
            (6 | 7, Some((base_pack, base_offset))) => {
                let (kind, source) = self.read_packed(base_pack, base_offset, depth + 1)?;
                (kind, apply_delta(&source, &data)?)
            }
            _ => return None,
        };
        if result.1.len() < CACHE_BYTES / 8 {
            if self.cached_bytes + result.1.len() > CACHE_BYTES {
                self.cache.clear();
                self.cached_bytes = 0;
            }
            self.cached_bytes += result.1.len();
            self.cache.insert((pack, offset), result.clone());
        }
        Some(result)
    }
}

fn read_index(path: &Path) -> Option<Pack> {
    let bytes = fs::read(path).ok()?;
    if bytes.get(0..8)? != b"\xfftOc\x00\x00\x00\x02" {
        return None;
    }
    let word = |at: usize| -> Option<u32> {
        Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    let count = word(8 + 255 * 4)? as usize;
    let names_at = 8 + 256 * 4;
    let offsets_at = names_at + count * 20 + count * 4;
    let large_at = offsets_at + count * 4;
    let mut names = Vec::with_capacity(count);
    let mut offsets = Vec::with_capacity(count);
    for index in 0..count {
        names.push(
            bytes
                .get(names_at + index * 20..names_at + index * 20 + 20)?
                .try_into()
                .ok()?,
        );
        let small = word(offsets_at + index * 4)?;
        let offset = if small & 0x8000_0000 != 0 {
            let at = large_at + (small & 0x7fff_ffff) as usize * 8;
            u64::from_be_bytes(bytes.get(at..at + 8)?.try_into().ok()?)
        } else {
            u64::from(small)
        };
        offsets.push(offset);
    }
    Some(Pack {
        pack: path.with_extension("pack"),
        names,
        offsets,
    })
}

fn from_hex(name: &str) -> Option<[u8; 20]> {
    if name.len() != 40 {
        return None;
    }
    let mut out = [0_u8; 20];
    for (index, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(name.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

/// Applies a Git delta to its base.
fn apply_delta(base: &[u8], delta: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    let varint = |at: &mut usize| -> Option<usize> {
        let mut value = 0_usize;
        let mut shift = 0;
        loop {
            let byte = *delta.get(*at)?;
            *at += 1;
            value |= usize::from(byte & 0x7f).checked_shl(shift)?;
            shift += 7;
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
    };
    let source_size = varint(&mut at)?;
    let target_size = varint(&mut at)?;
    if source_size != base.len() || target_size > MAX_OBJECT_BYTES {
        return None;
    }
    let mut out = Vec::with_capacity(target_size);
    while at < delta.len() {
        let op = delta[at];
        at += 1;
        if op & 0x80 != 0 {
            let mut offset = 0_usize;
            let mut size = 0_usize;
            for bit in 0..4 {
                if op & (1 << bit) != 0 {
                    offset |= usize::from(*delta.get(at)?) << (8 * bit);
                    at += 1;
                }
            }
            for bit in 0..3 {
                if op & (0x10 << bit) != 0 {
                    size |= usize::from(*delta.get(at)?) << (8 * bit);
                    at += 1;
                }
            }
            if size == 0 {
                size = 0x10000;
            }
            out.extend_from_slice(base.get(offset..offset.checked_add(size)?)?);
        } else if op != 0 {
            let length = usize::from(op);
            out.extend_from_slice(delta.get(at..at + length)?);
            at += length;
        } else {
            return None;
        }
    }
    (out.len() == target_size).then_some(out)
}

/// Decompresses a zlib stream (RFC 1950) of at most `limit` bytes.
pub fn inflate(data: &[u8], limit: usize) -> Option<Vec<u8>> {
    let header = data.get(0..2)?;
    if header[0] & 0x0f != 8
        || (u16::from(header[0]) << 8 | u16::from(header[1])) % 31 != 0
        || header[1] & 0x20 != 0
    {
        return None;
    }
    let mut decoder = Inflater {
        input: &data[2..],
        at: 0,
        bits: 0,
        count: 0,
        out: Vec::new(),
        limit,
    };
    decoder.run()?;
    Some(decoder.out)
}

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Option<Huffman> {
        let mut counts = [0_u16; 16];
        for length in lengths {
            counts[usize::from(*length)] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0_u16; 16];
        for index in 1..16 {
            offsets[index] = offsets[index - 1] + counts[index - 1];
        }
        let mut symbols = vec![0_u16; lengths.len()];
        for (symbol, length) in lengths.iter().enumerate() {
            if *length != 0 {
                let slot = &mut offsets[usize::from(*length)];
                *symbols.get_mut(usize::from(*slot))? = u16::try_from(symbol).ok()?;
                *slot += 1;
            }
        }
        Some(Huffman { counts, symbols })
    }
}

struct Inflater<'a> {
    input: &'a [u8],
    at: usize,
    bits: u32,
    count: u32,
    out: Vec<u8>,
    limit: usize,
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DISTANCE_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DISTANCE_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

impl Inflater<'_> {
    fn bit_field(&mut self, wanted: u32) -> Option<u32> {
        while self.count < wanted {
            let byte = *self.input.get(self.at)?;
            self.at += 1;
            self.bits |= u32::from(byte) << self.count;
            self.count += 8;
        }
        let value = self.bits & ((1_u32 << wanted) - 1);
        self.bits >>= wanted;
        self.count -= wanted;
        Some(value)
    }

    fn decode(&mut self, table: &Huffman) -> Option<u16> {
        let (mut code, mut first, mut index) = (0_i32, 0_i32, 0_i32);
        for length in 1..16 {
            code |= i32::try_from(self.bit_field(1)?).ok()?;
            let count = i32::from(table.counts[length]);
            if code - count < first {
                return table
                    .symbols
                    .get(usize::try_from(index + (code - first)).ok()?)
                    .copied();
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        None
    }

    fn run(&mut self) -> Option<()> {
        loop {
            let last = self.bit_field(1)?;
            match self.bit_field(2)? {
                0 => {
                    self.bits = 0;
                    self.count = 0;
                    let header = self.input.get(self.at..self.at + 4)?;
                    let length = usize::from(u16::from_le_bytes([header[0], header[1]]));
                    self.at += 4;
                    let block = self.input.get(self.at..self.at + length)?;
                    if self.out.len() + length > self.limit {
                        return None;
                    }
                    self.out.extend_from_slice(block);
                    self.at += length;
                }
                1 => {
                    let mut lengths = [0_u8; 288];
                    lengths[..144].fill(8);
                    lengths[144..256].fill(9);
                    lengths[256..280].fill(7);
                    lengths[280..].fill(8);
                    let literals = Huffman::new(&lengths)?;
                    let distances = Huffman::new(&[5_u8; 30])?;
                    self.block(&literals, &distances)?;
                }
                2 => {
                    let literal_count = self.bit_field(5)? as usize + 257;
                    let distance_count = self.bit_field(5)? as usize + 1;
                    let code_count = self.bit_field(4)? as usize + 4;
                    const ORDER: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut code_lengths = [0_u8; 19];
                    for position in ORDER.iter().take(code_count) {
                        code_lengths[*position] = u8::try_from(self.bit_field(3)?).ok()?;
                    }
                    let codes = Huffman::new(&code_lengths)?;
                    let mut lengths = vec![0_u8; literal_count + distance_count];
                    let mut index = 0;
                    while index < lengths.len() {
                        let symbol = self.decode(&codes)?;
                        let (value, repeat) = match symbol {
                            0..=15 => (u8::try_from(symbol).ok()?, 1),
                            16 => (
                                *lengths.get(index.checked_sub(1)?)?,
                                3 + self.bit_field(2)? as usize,
                            ),
                            17 => (0, 3 + self.bit_field(3)? as usize),
                            18 => (0, 11 + self.bit_field(7)? as usize),
                            _ => return None,
                        };
                        if index + repeat > lengths.len() {
                            return None;
                        }
                        lengths[index..index + repeat].fill(value);
                        index += repeat;
                    }
                    let literals = Huffman::new(&lengths[..literal_count])?;
                    let distances = Huffman::new(&lengths[literal_count..])?;
                    self.block(&literals, &distances)?;
                }
                _ => return None,
            }
            if last == 1 {
                return Some(());
            }
        }
    }

    fn block(&mut self, literals: &Huffman, distances: &Huffman) -> Option<()> {
        loop {
            let symbol = self.decode(literals)?;
            match symbol {
                0..=255 => {
                    if self.out.len() >= self.limit {
                        return None;
                    }
                    self.out.push(u8::try_from(symbol).ok()?);
                }
                256 => return Some(()),
                _ => {
                    let index = usize::from(symbol - 257);
                    let length = usize::from(*LENGTH_BASE.get(index)?)
                        + self.bit_field(u32::from(LENGTH_EXTRA[index]))? as usize;
                    let distance_symbol = usize::from(self.decode(distances)?);
                    let distance = usize::from(*DISTANCE_BASE.get(distance_symbol)?)
                        + self.bit_field(u32::from(DISTANCE_EXTRA[distance_symbol]))? as usize;
                    let start = self.out.len().checked_sub(distance)?;
                    if self.out.len() + length > self.limit {
                        return None;
                    }
                    for offset in 0..length {
                        let byte = self.out[start + offset];
                        self.out.push(byte);
                    }
                }
            }
        }
    }
}

/// Every file of a commit's tree, by path, with its object name.
pub fn commit_files(store: &mut Store, commit: &str) -> Option<HashMap<String, [u8; 20]>> {
    let (kind, body) = store.read(commit)?;
    if kind != Kind::Commit {
        return None;
    }
    let text = std::str::from_utf8(&body).ok()?;
    let tree = text
        .lines()
        .next()?
        .strip_prefix("tree ")?
        .trim()
        .to_string();
    let mut files = HashMap::new();
    let mut pending = vec![(tree, String::new())];
    while let Some((name, prefix)) = pending.pop() {
        let (kind, body) = store.read(&name)?;
        if kind != Kind::Tree {
            return None;
        }
        let mut at = 0;
        while at < body.len() {
            let space = at + body[at..].iter().position(|byte| *byte == b' ')?;
            let nul = space + body[space..].iter().position(|byte| *byte == 0)?;
            let mode = std::str::from_utf8(&body[at..space]).ok()?;
            let entry = std::str::from_utf8(&body[space + 1..nul]).ok()?;
            let id: [u8; 20] = body.get(nul + 1..nul + 21)?.try_into().ok()?;
            at = nul + 21;
            let path = if prefix.is_empty() {
                entry.to_string()
            } else {
                format!("{prefix}/{entry}")
            };
            if mode == "40000" {
                let hex: String = id.iter().map(|byte| format!("{byte:02x}")).collect();
                pending.push((hex, path));
            } else {
                files.insert(path, id);
            }
        }
    }
    Some(files)
}

#[cfg(test)]
mod tests {
    use super::{apply_delta, inflate};

    #[test]
    fn inflates_stored_fixed_and_dynamic_blocks() {
        // zlib.compress(b"hello hello hello hello", level 9): a fixed block.
        let fixed = [
            0x78, 0xda, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x01, 0x68, 0x03,
            0x08, 0xb1,
        ];
        assert_eq!(inflate(&fixed, 100).unwrap(), b"hello hello hello hello");
        // zlib.compress(b"abc", level 0): a stored block.
        let stored = [
            0x78, 0x01, 0x01, 0x03, 0x00, 0xfc, 0xff, 0x61, 0x62, 0x63, 0x02, 0x4d, 0x01, 0x27,
        ];
        assert_eq!(inflate(&stored, 100).unwrap(), b"abc");
        assert!(inflate(&fixed, 5).is_none(), "the size limit was ignored");
        // Varied text, which zlib codes with a dynamic block.
        let dynamic = [
            0x78, 0xda, 0x7d, 0x97, 0x59, 0x6e, 0xc3, 0x30, 0x0c, 0x44, 0xaf, 0xe2, 0xab, 0x59,
            0xa8, 0xd1, 0x14, 0x48, 0xda, 0x00, 0xf5, 0x17, 0x4f, 0x1f, 0xc4, 0x52, 0xa2, 0x37,
            0xe4, 0xc4, 0x1f, 0x76, 0x64, 0x2d, 0x5c, 0x87, 0x43, 0x25, 0xb6, 0x7d, 0x5d, 0xbe,
            0xd7, 0xdb, 0x6d, 0x5d, 0x9e, 0xa3, 0xf5, 0x7a, 0xbf, 0xac, 0x4b, 0x7b, 0x0e, 0x8f,
            0x57, 0xcc, 0xc9, 0xaf, 0xed, 0xaa, 0x1b, 0x5e, 0xcf, 0xf1, 0xd1, 0x57, 0xdf, 0xf3,
            0xd8, 0xc6, 0x73, 0x5e, 0xda, 0x50, 0x7f, 0xff, 0xff, 0xb9, 0xfe, 0xfd, 0x2e, 0xd3,
            0xa0, 0x2e, 0x6d, 0x4c, 0x63, 0xaa, 0x9f, 0x8d, 0xb7, 0xee, 0x96, 0xc5, 0xee, 0x97,
            0x97, 0x1d, 0xc7, 0xa6, 0xfe, 0xd9, 0xdf, 0x41, 0x99, 0x7d, 0x77, 0x97, 0x4c, 0x07,
            0xc6, 0x32, 0x4e, 0x0c, 0x89, 0x63, 0x61, 0x6a, 0x9d, 0xc6, 0xc6, 0x1c, 0x4e, 0xf5,
            0x08, 0x43, 0xe8, 0x8b, 0x36, 0x41, 0x9c, 0x68, 0x86, 0x5f, 0xba, 0xc0, 0x50, 0x21,
            0x43, 0xb0, 0x17, 0xd1, 0xea, 0xb3, 0x0c, 0x8f, 0x86, 0x74, 0xcc, 0x8d, 0x07, 0x9a,
            0xb3, 0x33, 0x7a, 0xcc, 0xda, 0x31, 0xb3, 0x03, 0x03, 0xfa, 0x90, 0xca, 0x98, 0xfc,
            0x2e, 0x3f, 0x41, 0x60, 0xfc, 0x0a, 0x3c, 0x24, 0x7c, 0x7d, 0x8e, 0x12, 0xf2, 0x03,
            0xdf, 0xb3, 0xff, 0x00, 0x11, 0xb5, 0x67, 0xc0, 0x23, 0xfc, 0x27, 0x1b, 0x66, 0xf8,
            0xd4, 0x87, 0x9c, 0xea, 0x96, 0x8c, 0xaa, 0x6f, 0x41, 0x57, 0xd6, 0xa8, 0x00, 0xa0,
            0xfb, 0xa8, 0x06, 0x4e, 0x8b, 0x34, 0x31, 0x0a, 0x78, 0xc5, 0x59, 0x66, 0x66, 0xfa,
            0xc4, 0x6f, 0xc0, 0xab, 0xab, 0x38, 0x83, 0x26, 0x24, 0xe3, 0x5c, 0x38, 0xbe, 0xa0,
            0xf4, 0x62, 0x10, 0xd1, 0x0b, 0x41, 0x5a, 0x81, 0x35, 0x97, 0xba, 0x51, 0xa1, 0x50,
            0x40, 0xc9, 0xb0, 0x11, 0xf4, 0x1c, 0x47, 0x3e, 0xc4, 0x10, 0x34, 0x55, 0x5c, 0x41,
            0xae, 0x51, 0x31, 0x31, 0xaa, 0xe4, 0xd7, 0x0f, 0x86, 0x9a, 0x5e, 0x0d, 0xa8, 0x78,
            0xa8, 0x9e, 0x15, 0x36, 0xc9, 0xb0, 0x24, 0x90, 0xd4, 0x44, 0xf8, 0xc7, 0x4c, 0xb4,
            0x94, 0x57, 0x3d, 0x44, 0x50, 0x3b, 0x8f, 0x73, 0xa2, 0x52, 0x8e, 0x32, 0x48, 0xf2,
            0x67, 0x2d, 0x93, 0xa8, 0xe5, 0x47, 0xcf, 0x53, 0x6f, 0xa2, 0x7a, 0x92, 0x95, 0xf4,
            0x8c, 0x04, 0xc6, 0x70, 0x1d, 0xb1, 0x10, 0xf9, 0x6c, 0x72, 0xe1, 0xdb, 0x05, 0x2c,
            0x91, 0xba, 0xb4, 0x84, 0x77, 0x4a, 0xb7, 0x05, 0x9b, 0x22, 0x2f, 0x13, 0xa7, 0x59,
            0x6c, 0xc5, 0x42, 0xd3, 0x01, 0x4b, 0xe2, 0xc3, 0x37, 0x83, 0xc2, 0xae, 0xea, 0x02,
            0xcd, 0xd1, 0x24, 0xfa, 0xc2, 0x70, 0x3d, 0x21, 0x6a, 0x33, 0x64, 0x09, 0xd6, 0xf6,
            0xcf, 0xb1, 0x61, 0x01, 0xd5, 0x5c, 0x78, 0x27, 0xd1, 0x08, 0x3d, 0x30, 0xf1, 0xcb,
            0x35, 0xd8, 0xbc, 0x16, 0x35, 0x9c, 0x5e, 0xaa, 0xaf, 0x82, 0xa6, 0xd2, 0x4f, 0x62,
            0x3b, 0x65, 0x97, 0xb0, 0x1c, 0x92, 0x5b, 0xa2, 0xf1, 0xfe, 0x13, 0x2e, 0xf2, 0xed,
            0xb0, 0xda, 0xa6, 0xd2, 0x9a, 0xa1, 0x61, 0x97, 0x51, 0xe9, 0x56, 0xb6, 0xa9, 0xb5,
            0xdc, 0x6b, 0x50, 0xee, 0x29, 0xa5, 0x9f, 0x50, 0xe0, 0x42, 0xde, 0x5c, 0x3f, 0xb6,
            0xfd, 0xb2, 0x36, 0x45, 0x69, 0xd8, 0x5e, 0xc2, 0x87, 0x62, 0x08, 0x57, 0xf0, 0x95,
            0xca, 0xe5, 0x4e, 0x53, 0xcb, 0x33, 0x5d, 0x00, 0x0d, 0xe3, 0xc2, 0x47, 0x43, 0x98,
            0x0e, 0x5a, 0x38, 0x51, 0xef, 0x97, 0x74, 0xbe, 0x6d, 0xbe, 0xbe, 0x0d, 0xff, 0xb6,
            0xcd, 0xf5, 0xf1, 0x7c, 0x1f, 0xab, 0xee, 0x9f, 0x5d, 0x37, 0x43, 0x18, 0xda, 0xb2,
            0x71, 0x98, 0x3f, 0x25, 0x1e, 0xab, 0x0a, 0x22, 0x15, 0x58, 0xb3, 0x29, 0x6e, 0xe9,
            0x94, 0xa5, 0xb5, 0xbd, 0x5e, 0xb0, 0xb4, 0x80, 0x32, 0xc0, 0x1f, 0xea, 0xa8, 0xe8,
            0x8c,
        ];
        let expected = {
            let mut text = Vec::new();
            for (index, word) in [
                5, 2, 6, 0, 1, 1, 5, 0, 3, 0, 1, 6, 6, 1, 3, 1, 6, 0, 1, 3, 0, 6, 0, 3, 0, 2, 4, 6,
                2, 1, 4, 2, 1, 3, 5, 1, 1, 0, 3, 7, 6, 5, 7, 7, 5, 4, 3, 2, 3, 1, 4, 7, 5, 7, 4, 1,
                1, 6, 2, 5, 2, 7, 6, 0, 1, 5, 5, 5, 7, 7, 1, 1, 4, 7, 1, 0, 4, 7, 4, 6, 5, 0, 7, 5,
                2, 1, 7, 0, 3, 4, 2, 3, 6, 6, 7, 1, 2, 7, 6, 4, 2, 6, 4, 6, 5, 6, 3, 2, 1, 2, 2, 3,
                3, 0, 7, 2, 4, 4, 0, 2, 6, 5, 5, 2, 0, 7, 6, 6, 6, 6, 1, 7, 6, 0, 3, 1, 3, 7, 2, 1,
                5, 0, 1, 0, 2, 1, 5, 0, 1, 3, 6, 2, 4, 5, 5, 7, 1, 1, 7, 7, 7, 7, 4, 1, 2, 1, 5, 4,
                7, 2, 0, 3, 5, 2, 0, 4, 1, 4, 5, 2, 5, 3, 5, 3, 3, 3, 6, 3, 3, 7, 5, 0, 0, 4, 7, 4,
                3, 5, 7, 5, 5, 1, 3, 1, 3, 7, 3, 5, 3, 7, 0, 7, 5, 1, 1, 6, 3, 7, 2, 6, 5, 1, 6, 7,
                6, 1, 2, 2, 2, 0, 2, 7, 2, 7, 5, 2, 2, 0, 0, 1, 2, 6, 3, 3, 0, 4, 3, 4, 3, 5, 4, 6,
                2, 0, 5, 7, 6, 2, 2, 0, 7, 2, 0, 2, 2, 2, 7, 1, 0, 5, 7, 1, 0, 3, 3, 4, 0, 1, 7, 0,
                1, 7, 5, 3, 4, 7, 7, 3, 4, 3, 7, 2, 6, 1, 6, 7, 5, 1, 3, 6, 1, 3, 4, 1, 2, 5, 2, 4,
                2, 7, 3, 1, 6, 7, 2, 3, 2, 6, 6, 5, 6, 3, 5, 5, 1, 5, 0, 5, 7, 7, 0, 6, 5, 4, 1, 1,
                3, 1, 1, 4, 4, 0, 2, 4, 2, 6, 4, 6, 2, 7, 5, 1, 4, 0, 2, 6, 1, 4, 0, 1, 4, 1, 3, 1,
                4, 1, 7, 0, 5, 6, 4, 2, 0, 3, 1, 2, 4, 0, 2, 3, 4, 4, 3, 4, 7, 2, 4, 5, 0, 4, 0, 0,
                0, 3, 7, 3, 7, 1, 6, 7, 6, 4, 3, 3, 5, 3, 2, 6, 5, 0, 2, 0, 1, 4, 6, 2, 0, 1, 6, 4,
                3, 4, 0, 7, 2, 2, 4, 7, 0, 4, 5, 5, 5, 3, 0, 4, 3, 5, 2, 0, 5, 6, 1, 7, 4, 3, 3, 0,
                1, 4, 1, 2, 6, 0, 6, 0, 4, 4, 3, 1, 2, 6, 5, 7, 2, 4, 2, 0, 6, 2, 0, 3, 1, 0, 0, 2,
                5, 1, 6, 7, 0, 0, 3, 7, 4, 0, 7, 1, 1, 1, 7, 4, 1, 4, 3, 3, 3, 7, 7, 6, 1, 7, 4, 0,
                3, 1, 2, 5, 4, 4, 2, 0, 7, 0, 7, 4, 1, 3, 7, 4, 4, 7, 7, 7, 1, 3, 4, 1, 7, 0, 4, 7,
                1, 7, 4, 6, 3, 3, 1, 1, 2, 4, 5, 2, 4, 1, 5, 3, 7, 7, 6, 0, 2, 0, 7, 7, 6, 4, 2, 6,
                5, 6, 5, 1, 5, 0, 5, 5, 6, 1, 3, 0, 4, 4, 5, 1, 6, 6, 1, 5, 6, 4, 0, 4, 1, 0, 4, 2,
                3, 4, 6, 5, 3, 5, 6, 0, 6, 3, 1, 0,
            ]
            .iter()
            .enumerate()
            {
                if index > 0 {
                    text.push(b' ');
                }
                text.extend_from_slice(
                    [
                        &b"alpha"[..],
                        b"beta",
                        b"gamma",
                        b"delta",
                        b"epsilon",
                        b"zeta",
                        b"eta",
                        b"theta",
                    ][*word],
                );
            }
            text
        };
        assert_eq!(inflate(&dynamic, 10_000).unwrap(), expected);
    }

    #[test]
    fn applies_copy_and_insert_instructions() {
        let base = b"0123456789";
        // Source 10, target 7: copy 4 bytes from offset 2, insert "xyz".
        let delta = [10, 7, 0x91, 2, 4, 3, b'x', b'y', b'z'];
        assert_eq!(apply_delta(base, &delta).unwrap(), b"2345xyz");
    }
}
