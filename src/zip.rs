//! ZIP archives, written and verified without any library: CRC-32, a
//! DEFLATE compressor (RFC 1951) with dynamic Huffman blocks, the ZIP and
//! ZIP64 records, and a streaming reader that inflates every entry again to
//! check it.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};

// ------------------------------------------------------------------ CRC

const fn crc_table() -> [u32; 256] {
    let mut table = [0_u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut value = index as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 == 1 {
                0xEDB8_8320 ^ (value >> 1)
            } else {
                value >> 1
            };
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
}

static CRC_TABLE: [u32; 256] = crc_table();

/// CRC-32 as ZIP uses it, fed in pieces.
#[derive(Clone, Copy)]
pub struct Crc(u32);

impl Crc {
    pub fn new() -> Self {
        Crc(0xFFFF_FFFF)
    }

    pub fn update(&mut self, data: &[u8]) {
        let mut value = self.0;
        for byte in data {
            value = CRC_TABLE[((value ^ u32::from(*byte)) & 0xFF) as usize] ^ (value >> 8);
        }
        self.0 = value;
    }

    pub fn value(self) -> u32 {
        self.0 ^ 0xFFFF_FFFF
    }
}

// ------------------------------------------------------------- deflate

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
/// The order in which code-length code lengths are sent.
const CODE_LENGTH_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

const WINDOW: usize = 32 * 1024;
const MIN_MATCH: usize = 3;
const MAX_MATCH: usize = 258;
const HASH_BITS: u32 = 15;
/// How many earlier places with the same three bytes are tried.
const MAX_CHAIN: usize = 48;
/// A match this long is taken without looking further.
const NICE_MATCH: usize = 128;
/// Input compressed in one go; earlier input stays as history.
const CHUNK: usize = 256 * 1024;
/// Tokens in one block.
const BLOCK_TOKENS: usize = 32 * 1024;

#[derive(Clone, Copy)]
struct Token {
    /// Zero for a literal.
    length: u16,
    /// The literal byte, or the distance of a match.
    value: u16,
}

/// Bits written least significant first, as DEFLATE wants them.
struct Bits {
    bytes: Vec<u8>,
    buffer: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u32, count: u32) {
        self.buffer |= u64::from(value) << self.count;
        self.count += count;
        while self.count >= 8 {
            self.bytes.push(self.buffer as u8);
            self.buffer >>= 8;
            self.count -= 8;
        }
    }

    fn align(&mut self) {
        if self.count > 0 {
            self.bytes.push(self.buffer as u8);
            self.buffer = 0;
            self.count = 0;
        }
    }
}

fn length_code(length: usize) -> usize {
    LENGTH_BASE
        .iter()
        .rposition(|base| usize::from(*base) <= length)
        .unwrap_or(0)
}

fn distance_code(distance: usize) -> usize {
    DISTANCE_BASE
        .iter()
        .rposition(|base| usize::from(*base) <= distance)
        .unwrap_or(0)
}

/// Huffman code lengths of at most `limit` bits for these frequencies.
fn code_lengths(frequencies: &[u32], limit: u8) -> Vec<u8> {
    let mut frequencies = frequencies.to_vec();
    loop {
        let used: Vec<usize> = (0..frequencies.len())
            .filter(|i| frequencies[*i] > 0)
            .collect();
        let mut lengths = vec![0_u8; frequencies.len()];
        match used.len() {
            0 => return lengths,
            1 => {
                lengths[used[0]] = 1;
                return lengths;
            }
            _ => {}
        }
        // Nodes: leaves first, then the joined ones. Each node remembers
        // its parent, which gives every leaf its depth.
        let mut weight: Vec<u64> = used.iter().map(|i| u64::from(frequencies[*i])).collect();
        let mut parent: Vec<usize> = vec![usize::MAX; used.len()];
        let mut heap: std::collections::BinaryHeap<std::cmp::Reverse<(u64, usize)>> = (0..used
            .len())
            .map(|node| std::cmp::Reverse((weight[node], node)))
            .collect();
        while heap.len() > 1 {
            let std::cmp::Reverse((first_weight, first)) = heap.pop().expect("two nodes");
            let std::cmp::Reverse((second_weight, second)) = heap.pop().expect("two nodes");
            let node = weight.len();
            weight.push(first_weight + second_weight);
            parent.push(usize::MAX);
            parent[first] = node;
            parent[second] = node;
            heap.push(std::cmp::Reverse((first_weight + second_weight, node)));
        }
        let mut longest = 0;
        for (leaf, symbol) in used.iter().enumerate() {
            let mut depth = 0_u8;
            let mut node = leaf;
            while parent[node] != usize::MAX {
                node = parent[node];
                depth += 1;
            }
            lengths[*symbol] = depth;
            longest = longest.max(depth);
        }
        if longest <= limit {
            return lengths;
        }
        // Too deep: flatten the frequencies and build again.
        for frequency in &mut frequencies {
            if *frequency > 0 {
                *frequency = (*frequency >> 1).max(1);
            }
        }
    }
}

/// Canonical codes for code lengths, bit-reversed for writing.
fn codes(lengths: &[u8]) -> Vec<u32> {
    let mut counts = [0_u32; 16];
    for length in lengths {
        counts[usize::from(*length)] += 1;
    }
    counts[0] = 0;
    let mut next = [0_u32; 16];
    let mut code = 0;
    for bits in 1..16 {
        code = (code + counts[bits - 1]) << 1;
        next[bits] = code;
    }
    lengths
        .iter()
        .map(|length| {
            if *length == 0 {
                return 0;
            }
            let value = next[usize::from(*length)];
            next[usize::from(*length)] += 1;
            value.reverse_bits() >> (32 - u32::from(*length))
        })
        .collect()
}

/// Run-length codes of the code lengths: (symbol, extra bits value).
fn run_lengths(lengths: &[u8]) -> Vec<(u8, u8)> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < lengths.len() {
        let value = lengths[index];
        let mut run = 1;
        while index + run < lengths.len() && lengths[index + run] == value {
            run += 1;
        }
        let mut left = run;
        if value == 0 {
            while left >= 11 {
                let take = left.min(138);
                out.push((18, (take - 11) as u8));
                left -= take;
            }
            if left >= 3 {
                out.push((17, (left - 3) as u8));
                left = 0;
            }
        } else {
            out.push((value, 0));
            left -= 1;
            while left >= 3 {
                let take = left.min(6);
                out.push((16, (take - 3) as u8));
                left -= take;
            }
        }
        for _ in 0..left {
            out.push((value, 0));
        }
        index += run;
    }
    out
}

/// A DEFLATE stream written in pieces.
pub struct Deflater {
    /// History (up to one window) followed by input not compressed yet.
    data: Vec<u8>,
    history: usize,
    bits: Bits,
}

impl Deflater {
    pub fn new() -> Self {
        Deflater {
            data: Vec::with_capacity(WINDOW + CHUNK),
            history: 0,
            bits: Bits {
                bytes: Vec::with_capacity(CHUNK),
                buffer: 0,
                count: 0,
            },
        }
    }

    /// Adds input; returns compressed bytes that are ready.
    pub fn push(&mut self, input: &[u8]) -> Vec<u8> {
        self.data.extend_from_slice(input);
        while self.data.len() - self.history >= CHUNK {
            self.compress(self.history + CHUNK, false);
        }
        std::mem::take(&mut self.bits.bytes)
    }

    /// Compresses what is left and ends the stream.
    pub fn finish(mut self) -> Vec<u8> {
        let end = self.data.len();
        self.compress(end, true);
        self.bits.align();
        self.bits.bytes
    }

    /// Compresses `data[history..end]` into blocks.
    fn compress(&mut self, end: usize, last: bool) {
        let tokens = self.tokens(end);
        let mut start = self.history;
        let mut position = self.history;
        let mut first = 0;
        while first < tokens.len() || (last && first == tokens.len() && start == position) {
            let block_end = (first + BLOCK_TOKENS).min(tokens.len());
            let block = &tokens[first..block_end];
            let covered: usize = block
                .iter()
                .map(|token| {
                    if token.length == 0 {
                        1
                    } else {
                        usize::from(token.length)
                    }
                })
                .sum();
            position += covered;
            let final_block = last && block_end == tokens.len();
            self.block(block, start, position, final_block);
            start = position;
            first = block_end;
            if final_block {
                break;
            }
        }
        // Keep one window of history for the next piece.
        let keep_from = end.saturating_sub(WINDOW);
        self.data.drain(..keep_from);
        self.history = end - keep_from;
    }

    /// Finds literals and matches in `data[history..end]`.
    fn tokens(&self, end: usize) -> Vec<Token> {
        let data = &self.data[..end];
        let mut head = vec![u32::MAX; 1 << HASH_BITS];
        let mut previous = vec![u32::MAX; data.len()];
        let hash = |at: usize| -> usize {
            ((usize::from(data[at]) << 10)
                ^ (usize::from(data[at + 1]) << 5)
                ^ usize::from(data[at + 2]))
                & ((1 << HASH_BITS) - 1)
        };
        let insert = |at: usize, head: &mut Vec<u32>, previous: &mut Vec<u32>| {
            if at + MIN_MATCH <= data.len() {
                let slot = hash(at);
                previous[at] = head[slot];
                head[slot] = at as u32;
            }
        };
        for at in 0..self.history {
            insert(at, &mut head, &mut previous);
        }
        let longest = |at: usize, head: &Vec<u32>, previous: &Vec<u32>| -> (usize, usize) {
            if at + MIN_MATCH > data.len() {
                return (0, 0);
            }
            let limit = (data.len() - at).min(MAX_MATCH);
            let mut candidate = head[hash(at)];
            let (mut best, mut best_distance) = (0, 0);
            let mut tries = 0;
            while candidate != u32::MAX && tries < MAX_CHAIN {
                let from = candidate as usize;
                let distance = at - from;
                if distance > WINDOW {
                    break;
                }
                if data[from + best] == data[at + best] {
                    let mut length = 0;
                    while length < limit && data[from + length] == data[at + length] {
                        length += 1;
                    }
                    if length > best {
                        best = length;
                        best_distance = distance;
                        if length >= NICE_MATCH || length == limit {
                            break;
                        }
                    }
                }
                candidate = previous[from];
                tries += 1;
            }
            if best >= MIN_MATCH {
                (best, best_distance)
            } else {
                (0, 0)
            }
        };

        let mut tokens = Vec::with_capacity((end - self.history) / 2);
        let mut at = self.history;
        while at < end {
            let (length, distance) = longest(at, &head, &previous);
            insert(at, &mut head, &mut previous);
            if length == 0 {
                tokens.push(Token {
                    length: 0,
                    value: u16::from(data[at]),
                });
                at += 1;
                continue;
            }
            // One step of lazy matching: a longer match one byte later wins.
            if length < NICE_MATCH && at + 1 < end {
                let (next, _) = longest(at + 1, &head, &previous);
                if next > length {
                    tokens.push(Token {
                        length: 0,
                        value: u16::from(data[at]),
                    });
                    at += 1;
                    continue;
                }
            }
            tokens.push(Token {
                length: length as u16,
                value: distance as u16,
            });
            for offset in 1..length {
                insert(at + offset, &mut head, &mut previous);
            }
            at += length;
        }
        tokens
    }

    /// Writes one block for `tokens`, which cover `data[start..end]`: with
    /// dynamic Huffman codes, or stored when that is smaller.
    fn block(&mut self, tokens: &[Token], start: usize, end: usize, last: bool) {
        let mut literal_counts = vec![0_u32; 286];
        let mut distance_counts = vec![0_u32; 30];
        let mut extra_bits = 0_u64;
        for token in tokens {
            if token.length == 0 {
                literal_counts[usize::from(token.value)] += 1;
            } else {
                let code = length_code(usize::from(token.length));
                literal_counts[257 + code] += 1;
                let distance = distance_code(usize::from(token.value));
                distance_counts[distance] += 1;
                extra_bits += u64::from(LENGTH_EXTRA[code]) + u64::from(DISTANCE_EXTRA[distance]);
            }
        }
        literal_counts[256] = 1;
        // A code of one symbol is incomplete, which some readers refuse.
        if literal_counts.iter().filter(|count| **count > 0).count() < 2 {
            literal_counts[0] += 1;
        }
        let literal_lengths = code_lengths(&literal_counts, 15);
        let mut distance_lengths = code_lengths(&distance_counts, 15);
        if distance_lengths.iter().all(|length| *length == 0) {
            distance_lengths[0] = 1;
        }
        let literal_used = (257..=286)
            .rev()
            .find(|count| literal_lengths[count - 1] != 0)
            .unwrap_or(257);
        let distance_used = (1..=30)
            .rev()
            .find(|count| distance_lengths[count - 1] != 0)
            .unwrap_or(1);
        let mut all = literal_lengths[..literal_used].to_vec();
        all.extend_from_slice(&distance_lengths[..distance_used]);
        let runs = run_lengths(&all);
        let mut run_counts = vec![0_u32; 19];
        for (symbol, _) in &runs {
            run_counts[usize::from(*symbol)] += 1;
        }
        // Readers refuse an incomplete code-length code, so it has at least
        // two symbols even when only one is used.
        if run_counts.iter().filter(|count| **count > 0).count() < 2 {
            let unused = if run_counts[0] == 0 { 0 } else { 18 };
            run_counts[unused] += 1;
        }
        let run_lengths_bits = code_lengths(&run_counts, 7);
        let order_used = (4..=19)
            .rev()
            .find(|count| run_lengths_bits[CODE_LENGTH_ORDER[count - 1]] != 0)
            .unwrap_or(4);

        let mut dynamic_bits = 3 + 5 + 5 + 4 + 3 * order_used as u64 + extra_bits;
        for (symbol, _) in &runs {
            dynamic_bits += u64::from(run_lengths_bits[usize::from(*symbol)])
                + match symbol {
                    16 => 2,
                    17 => 3,
                    18 => 7,
                    _ => 0,
                };
        }
        for (symbol, count) in literal_counts.iter().enumerate() {
            dynamic_bits += u64::from(*count) * u64::from(literal_lengths[symbol]);
        }
        for (symbol, count) in distance_counts.iter().enumerate() {
            dynamic_bits += u64::from(*count) * u64::from(distance_lengths[symbol]);
        }
        let raw = end - start;
        let stored_bits = ((raw + 5 * raw.div_ceil(65_535).max(1)) * 8 + 10) as u64;

        if stored_bits < dynamic_bits {
            let mut from = start;
            loop {
                let take = (end - from).min(65_535);
                let final_piece = last && from + take == end;
                self.bits.put(u32::from(final_piece), 1);
                self.bits.put(0, 2);
                self.bits.align();
                self.bits
                    .bytes
                    .extend_from_slice(&(take as u16).to_le_bytes());
                self.bits
                    .bytes
                    .extend_from_slice(&(!(take as u16)).to_le_bytes());
                self.bits
                    .bytes
                    .extend_from_slice(&self.data[from..from + take]);
                from += take;
                if from >= end {
                    break;
                }
            }
            return;
        }

        let literal_codes = codes(&literal_lengths);
        let distance_codes = codes(&distance_lengths);
        let run_codes = codes(&run_lengths_bits);
        self.bits.put(u32::from(last), 1);
        self.bits.put(2, 2);
        self.bits.put((literal_used - 257) as u32, 5);
        self.bits.put((distance_used - 1) as u32, 5);
        self.bits.put((order_used - 4) as u32, 4);
        for position in CODE_LENGTH_ORDER.iter().take(order_used) {
            self.bits.put(u32::from(run_lengths_bits[*position]), 3);
        }
        for (symbol, extra) in &runs {
            let symbol = usize::from(*symbol);
            self.bits
                .put(run_codes[symbol], u32::from(run_lengths_bits[symbol]));
            match symbol {
                16 => self.bits.put(u32::from(*extra), 2),
                17 => self.bits.put(u32::from(*extra), 3),
                18 => self.bits.put(u32::from(*extra), 7),
                _ => {}
            }
        }
        for token in tokens {
            if token.length == 0 {
                let symbol = usize::from(token.value);
                self.bits
                    .put(literal_codes[symbol], u32::from(literal_lengths[symbol]));
            } else {
                let length = usize::from(token.length);
                let code = length_code(length);
                self.bits.put(
                    literal_codes[257 + code],
                    u32::from(literal_lengths[257 + code]),
                );
                self.bits.put(
                    (length - usize::from(LENGTH_BASE[code])) as u32,
                    u32::from(LENGTH_EXTRA[code]),
                );
                let distance = usize::from(token.value);
                let dcode = distance_code(distance);
                self.bits
                    .put(distance_codes[dcode], u32::from(distance_lengths[dcode]));
                self.bits.put(
                    (distance - usize::from(DISTANCE_BASE[dcode])) as u32,
                    u32::from(DISTANCE_EXTRA[dcode]),
                );
            }
        }
        self.bits
            .put(literal_codes[256], u32::from(literal_lengths[256]));
    }
}

// ------------------------------------------------------------- inflate

/// Bits looked up at once when decoding.
const FAST_BITS: u32 = 9;

/// A canonical Huffman decoding table, with a lookup table for codes of up
/// to `FAST_BITS` bits.
struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
    /// For each `FAST_BITS`-bit input: the symbol and its code length, or a
    /// length of zero when the code is longer.
    fast: Vec<(u16, u8)>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut table = Huffman::canonical(lengths)?;
        let reversed = codes(lengths);
        table.fast = vec![(0, 0); 1 << FAST_BITS];
        for (symbol, length) in lengths.iter().enumerate() {
            let length = u32::from(*length);
            if length == 0 || length > FAST_BITS {
                continue;
            }
            let code = reversed[symbol] as usize;
            for high in 0..(1_usize << (FAST_BITS - length)) {
                table.fast[code | (high << length)] = (symbol as u16, length as u8);
            }
        }
        Some(table)
    }

    fn canonical(lengths: &[u8]) -> Option<Self> {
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
                *symbols.get_mut(usize::from(*slot))? = symbol as u16;
                *slot += 1;
            }
        }
        Some(Huffman {
            counts,
            symbols,
            fast: Vec::new(),
        })
    }
}

/// Inflates a DEFLATE stream read from `input`, giving the output to
/// `sink` in pieces. Reads no more than `limit` compressed bytes.
struct Inflater<'a, R: Read> {
    input: io::Take<&'a mut R>,
    bits: u32,
    count: u32,
    window: Vec<u8>,
    produced: u64,
    /// Compressed bytes read ahead from `input`.
    buffer: Vec<u8>,
    at: usize,
}

impl<'a, R: Read> Inflater<'a, R> {
    fn new(input: io::Take<&'a mut R>) -> Self {
        Inflater {
            input,
            bits: 0,
            count: 0,
            window: Vec::with_capacity(4 * WINDOW),
            produced: 0,
            buffer: Vec::new(),
            at: 0,
        }
    }

    fn byte(&mut self) -> Option<u8> {
        if self.at == self.buffer.len() {
            self.buffer.resize(64 * 1024, 0);
            let read = self.input.read(&mut self.buffer).ok()?;
            self.buffer.truncate(read);
            self.at = 0;
            if read == 0 {
                return None;
            }
        }
        let byte = self.buffer[self.at];
        self.at += 1;
        Some(byte)
    }

    fn bits(&mut self, wanted: u32) -> Option<u32> {
        while self.count < wanted {
            self.bits |= u32::from(self.byte()?) << self.count;
            self.count += 8;
        }
        let value = self.bits & ((1_u32 << wanted) - 1);
        self.bits = if wanted == 32 { 0 } else { self.bits >> wanted };
        self.count -= wanted;
        Some(value)
    }

    fn decode(&mut self, table: &Huffman) -> Option<u16> {
        while self.count <= 24 {
            match self.byte() {
                Some(byte) => {
                    self.bits |= u32::from(byte) << self.count;
                    self.count += 8;
                }
                None => break,
            }
        }
        if self.count >= FAST_BITS {
            let (symbol, length) = table.fast[(self.bits & ((1 << FAST_BITS) - 1)) as usize];
            if length > 0 {
                self.bits >>= length;
                self.count -= u32::from(length);
                return Some(symbol);
            }
        }
        let (mut code, mut first, mut index) = (0_i32, 0_i32, 0_i32);
        for length in 1..16 {
            code |= self.bits(1)? as i32;
            let count = i32::from(table.counts[length]);
            if code - count < first {
                return table
                    .symbols
                    .get((index + (code - first)) as usize)
                    .copied();
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        None
    }

    fn emit(&mut self, byte: u8, sink: &mut dyn FnMut(&[u8])) {
        self.window.push(byte);
        self.produced += 1;
        if self.window.len() >= 4 * WINDOW {
            let flush = self.window.len() - WINDOW;
            sink(&self.window[..flush]);
            self.window.drain(..flush);
        }
    }

    fn run(&mut self, sink: &mut dyn FnMut(&[u8])) -> Option<()> {
        // Data already given to the sink still counts as history; the
        // window always keeps at least the last 32 KB.
        loop {
            let last = self.bits(1)?;
            match self.bits(2)? {
                0 => {
                    self.bits = 0;
                    self.count = 0;
                    let low = u16::from(self.byte()?) | (u16::from(self.byte()?) << 8);
                    let check = u16::from(self.byte()?) | (u16::from(self.byte()?) << 8);
                    if low != !check {
                        return None;
                    }
                    for _ in 0..low {
                        let byte = self.byte()?;
                        self.emit(byte, sink);
                    }
                }
                1 => {
                    let mut lengths = [0_u8; 288];
                    lengths[..144].fill(8);
                    lengths[144..256].fill(9);
                    lengths[256..280].fill(7);
                    lengths[280..].fill(8);
                    let literals = Huffman::new(&lengths)?;
                    let distances = Huffman::new(&[5_u8; 30])?;
                    self.block(&literals, &distances, sink)?;
                }
                2 => {
                    let literal_count = self.bits(5)? as usize + 257;
                    let distance_count = self.bits(5)? as usize + 1;
                    let code_count = self.bits(4)? as usize + 4;
                    let mut code_lengths = [0_u8; 19];
                    for position in CODE_LENGTH_ORDER.iter().take(code_count) {
                        code_lengths[*position] = self.bits(3)? as u8;
                    }
                    let run_codes = Huffman::new(&code_lengths)?;
                    let mut lengths = vec![0_u8; literal_count + distance_count];
                    let mut index = 0;
                    while index < lengths.len() {
                        let symbol = self.decode(&run_codes)?;
                        let (value, repeat) = match symbol {
                            0..=15 => (symbol as u8, 1),
                            16 => (
                                *lengths.get(index.checked_sub(1)?)?,
                                3 + self.bits(2)? as usize,
                            ),
                            17 => (0, 3 + self.bits(3)? as usize),
                            18 => (0, 11 + self.bits(7)? as usize),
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
                    self.block(&literals, &distances, sink)?;
                }
                _ => return None,
            }
            if last == 1 {
                sink(&self.window);
                self.window.clear();
                return Some(());
            }
        }
    }

    fn block(
        &mut self,
        literals: &Huffman,
        distances: &Huffman,
        sink: &mut dyn FnMut(&[u8]),
    ) -> Option<()> {
        loop {
            let symbol = self.decode(literals)?;
            match symbol {
                0..=255 => self.emit(symbol as u8, sink),
                256 => return Some(()),
                _ => {
                    let index = usize::from(symbol - 257);
                    let length = usize::from(*LENGTH_BASE.get(index)?)
                        + self.bits(u32::from(LENGTH_EXTRA[index]))? as usize;
                    let distance_symbol = usize::from(self.decode(distances)?);
                    let distance = usize::from(*DISTANCE_BASE.get(distance_symbol)?)
                        + self.bits(u32::from(DISTANCE_EXTRA[distance_symbol]))? as usize;
                    if distance > self.window.len() {
                        return None;
                    }
                    for _ in 0..length {
                        let byte = self.window[self.window.len() - distance];
                        self.emit(byte, sink);
                    }
                }
            }
        }
    }
}

// ----------------------------------------------------------------- ZIP

const LOCAL_SIGNATURE: u32 = 0x0403_4B50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4B50;
const END_SIGNATURE: u32 = 0x0605_4B50;
const ZIP64_END_SIGNATURE: u32 = 0x0606_4B50;
const ZIP64_LOCATOR_SIGNATURE: u32 = 0x0706_4B50;
/// From this size on, an entry carries ZIP64 sizes from the start.
const ZIP64_FROM: u64 = 0xFFFF_0000;
const FLAG_UTF8: u16 = 0x0800;
pub const METHOD_STORED: u16 = 0;
pub const METHOD_DEFLATED: u16 = 8;

/// One entry, as the central directory records it.
pub struct Entry {
    pub name: String,
    pub method: u16,
    pub crc: u32,
    pub compressed: u64,
    pub size: u64,
    pub offset: u64,
    pub zip64: bool,
    /// Windows file attributes; only the low byte is kept.
    pub attributes: u32,
    /// Windows file times: written, accessed, created.
    pub times: [u64; 3],
}

/// The year, month and day of a moment in seconds since 1970, in UTC.
pub fn civil_date(unix: u64) -> (i64, i64, i64) {
    // Howard Hinnant's algorithm.
    let z = (unix / 86_400) as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z - era * 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

/// A DOS date and time, which readers take as local time, from a Windows
/// file time in UTC.
fn dos_time(file_time: u64) -> (u16, u16) {
    dos_fields(crate::system::local_file_time(file_time))
}

/// DOS date and time fields of a file time, without any time zone change.
fn dos_fields(file_time: u64) -> (u16, u16) {
    let unix = (file_time / 10_000_000).saturating_sub(11_644_473_600);
    let seconds = unix % 86_400;
    let (year, month, day) = civil_date(unix);
    if year < 1980 {
        return (0, (1 << 5) | 1);
    }
    let time = ((seconds / 3600) << 11) | (((seconds % 3600) / 60) << 5) | ((seconds % 60) / 2);
    let date = (((year - 1980) as u64) << 9) | ((month as u64) << 5) | day as u64;
    (time as u16, date.min(u64::from(u16::MAX)) as u16)
}

/// A file to add, as the archive will record it.
pub struct NewFile<'a> {
    pub name: &'a str,
    /// The size the file had when it was listed.
    pub expected: u64,
    pub compress: bool,
    /// Windows file times: written, accessed, created.
    pub times: [u64; 3],
    pub attributes: u32,
}

/// A file's data, compressed ahead of writing, as one worker thread made it.
pub struct Prepared {
    pub method: u16,
    pub crc: u32,
    pub size: u64,
    pub data: Vec<u8>,
}

/// Reads a whole file and compresses it in memory.
pub fn prepare(source: &mut dyn Read, compress: bool) -> io::Result<Prepared> {
    let mut raw = Vec::new();
    source.read_to_end(&mut raw)?;
    let mut crc = Crc::new();
    crc.update(&raw);
    let size = raw.len() as u64;
    if !compress {
        return Ok(Prepared {
            method: METHOD_STORED,
            crc: crc.value(),
            size,
            data: raw,
        });
    }
    let mut deflater = Deflater::new();
    let mut data = Vec::with_capacity(raw.len() / 2);
    for piece in raw.chunks(CHUNK) {
        data.extend(deflater.push(piece));
    }
    data.extend(deflater.finish());
    Ok(Prepared {
        method: METHOD_DEFLATED,
        crc: crc.value(),
        size,
        data,
    })
}

/// Writes a ZIP archive entry by entry.
pub struct Writer {
    file: BufWriter<File>,
    position: u64,
    entries: Vec<Entry>,
}

impl Writer {
    pub fn create(file: File) -> Self {
        Writer {
            file: BufWriter::with_capacity(1024 * 1024, file),
            position: 0,
            entries: Vec::new(),
        }
    }

    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.position += bytes.len() as u64;
        Ok(())
    }

    fn local_header(&mut self, entry: &Entry) -> io::Result<()> {
        let mut header = Vec::with_capacity(64 + entry.name.len());
        let (time, date) = dos_time(entry.times[0]);
        header.extend_from_slice(&LOCAL_SIGNATURE.to_le_bytes());
        header.extend_from_slice(&(if entry.zip64 { 45_u16 } else { 20 }).to_le_bytes());
        header.extend_from_slice(&FLAG_UTF8.to_le_bytes());
        header.extend_from_slice(&entry.method.to_le_bytes());
        header.extend_from_slice(&time.to_le_bytes());
        header.extend_from_slice(&date.to_le_bytes());
        header.extend_from_slice(&entry.crc.to_le_bytes());
        if entry.zip64 {
            header.extend_from_slice(&u32::MAX.to_le_bytes());
            header.extend_from_slice(&u32::MAX.to_le_bytes());
        } else {
            header.extend_from_slice(&(entry.compressed as u32).to_le_bytes());
            header.extend_from_slice(&(entry.size as u32).to_le_bytes());
        }
        header.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
        header.extend_from_slice(&(if entry.zip64 { 20_u16 } else { 0 }).to_le_bytes());
        header.extend_from_slice(entry.name.as_bytes());
        if entry.zip64 {
            header.extend_from_slice(&1_u16.to_le_bytes());
            header.extend_from_slice(&16_u16.to_le_bytes());
            header.extend_from_slice(&entry.size.to_le_bytes());
            header.extend_from_slice(&entry.compressed.to_le_bytes());
        }
        self.put(&header)
    }

    /// Adds a folder entry, for a folder that holds nothing else.
    pub fn add_directory(
        &mut self,
        name: &str,
        times: [u64; 3],
        attributes: u32,
    ) -> io::Result<()> {
        let entry = Entry {
            name: format!("{name}/"),
            method: METHOD_STORED,
            crc: 0,
            compressed: 0,
            size: 0,
            offset: self.position,
            zip64: false,
            attributes: attributes | 0x10,
            times,
        };
        self.local_header(&entry)?;
        self.entries.push(entry);
        Ok(())
    }

    /// Adds a file whose data was compressed (or kept as it is) already.
    pub fn add_prepared(&mut self, file: &NewFile<'_>, prepared: &Prepared) -> io::Result<()> {
        let entry = Entry {
            name: file.name.to_string(),
            method: prepared.method,
            crc: prepared.crc,
            compressed: prepared.data.len() as u64,
            size: prepared.size,
            offset: self.position,
            zip64: prepared.size >= ZIP64_FROM,
            attributes: file.attributes,
            times: file.times,
        };
        self.local_header(&entry)?;
        self.put(&prepared.data)?;
        self.entries.push(entry);
        Ok(())
    }

    /// Adds a file read from `source`, which should hold `file.expected`
    /// bytes. Returns its CRC and the number of bytes read.
    pub fn add_file(
        &mut self,
        file: &NewFile<'_>,
        source: &mut dyn Read,
        deadline: &dyn Fn() -> bool,
    ) -> io::Result<(u32, u64)> {
        let (expected, compress) = (file.expected, file.compress);
        let (times, attributes) = (file.times, file.attributes);
        let mut entry = Entry {
            name: file.name.to_string(),
            method: if compress {
                METHOD_DEFLATED
            } else {
                METHOD_STORED
            },
            crc: 0,
            compressed: 0,
            size: expected,
            offset: self.position,
            zip64: expected >= ZIP64_FROM,
            attributes,
            times,
        };
        self.local_header(&entry)?;
        let header_end = self.position;
        let mut crc = Crc::new();
        let mut read_total = 0_u64;
        let mut buffer = vec![0_u8; CHUNK];
        let mut deflater = compress.then(Deflater::new);
        loop {
            if deadline() {
                return Err(io::Error::other("out of time"));
            }
            let read = source.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            let piece = &buffer[..read];
            crc.update(piece);
            read_total += read as u64;
            match &mut deflater {
                Some(deflater) => {
                    let out = deflater.push(piece);
                    self.put(&out)?;
                }
                None => self.put(piece)?,
            }
        }
        if let Some(deflater) = deflater {
            let out = deflater.finish();
            self.put(&out)?;
        }
        entry.crc = crc.value();
        entry.size = read_total;
        entry.compressed = self.position - header_end;
        if !entry.zip64
            && (entry.size >= u64::from(u32::MAX) || entry.compressed >= u64::from(u32::MAX))
        {
            return Err(io::Error::other(
                "a file grew past 4 GB while it was archived",
            ));
        }
        // Go back and fill in the CRC and sizes.
        self.file.seek(SeekFrom::Start(entry.offset + 14))?;
        self.file.write_all(&entry.crc.to_le_bytes())?;
        if entry.zip64 {
            self.file.seek(SeekFrom::Start(
                entry.offset + 30 + entry.name.len() as u64 + 4,
            ))?;
            self.file.write_all(&entry.size.to_le_bytes())?;
            self.file.write_all(&entry.compressed.to_le_bytes())?;
        } else {
            self.file
                .write_all(&(entry.compressed as u32).to_le_bytes())?;
            self.file.write_all(&(entry.size as u32).to_le_bytes())?;
        }
        self.file.seek(SeekFrom::Start(self.position))?;
        let result = (entry.crc, read_total);
        self.entries.push(entry);
        Ok(result)
    }

    /// Writes the central directory and the end records. Returns the
    /// entries and the size of the archive.
    pub fn finish(mut self) -> io::Result<(Vec<Entry>, u64)> {
        let central_start = self.position;
        let entries = std::mem::take(&mut self.entries);
        for entry in &entries {
            let needs64 = entry.zip64 || entry.offset >= u64::from(u32::MAX);
            let mut record = Vec::with_capacity(100 + entry.name.len());
            let (time, date) = dos_time(entry.times[0]);
            record.extend_from_slice(&CENTRAL_SIGNATURE.to_le_bytes());
            record.extend_from_slice(&(if needs64 { 45_u16 } else { 20 }).to_le_bytes());
            record.extend_from_slice(&(if needs64 { 45_u16 } else { 20 }).to_le_bytes());
            record.extend_from_slice(&FLAG_UTF8.to_le_bytes());
            record.extend_from_slice(&entry.method.to_le_bytes());
            record.extend_from_slice(&time.to_le_bytes());
            record.extend_from_slice(&date.to_le_bytes());
            record.extend_from_slice(&entry.crc.to_le_bytes());
            let mut zip64_extra = Vec::new();
            if needs64 {
                record.extend_from_slice(&u32::MAX.to_le_bytes());
                record.extend_from_slice(&u32::MAX.to_le_bytes());
                zip64_extra.extend_from_slice(&entry.size.to_le_bytes());
                zip64_extra.extend_from_slice(&entry.compressed.to_le_bytes());
                zip64_extra.extend_from_slice(&entry.offset.to_le_bytes());
            } else {
                record.extend_from_slice(&(entry.compressed as u32).to_le_bytes());
                record.extend_from_slice(&(entry.size as u32).to_le_bytes());
            }
            let mut extra = Vec::new();
            if needs64 {
                extra.extend_from_slice(&1_u16.to_le_bytes());
                extra.extend_from_slice(&(zip64_extra.len() as u16).to_le_bytes());
                extra.extend_from_slice(&zip64_extra);
            }
            // NTFS times, so that extracting keeps them exactly.
            extra.extend_from_slice(&0x000A_u16.to_le_bytes());
            extra.extend_from_slice(&32_u16.to_le_bytes());
            extra.extend_from_slice(&0_u32.to_le_bytes());
            extra.extend_from_slice(&1_u16.to_le_bytes());
            extra.extend_from_slice(&24_u16.to_le_bytes());
            for time in entry.times {
                extra.extend_from_slice(&time.to_le_bytes());
            }
            record.extend_from_slice(&(entry.name.len() as u16).to_le_bytes());
            record.extend_from_slice(&(extra.len() as u16).to_le_bytes());
            record.extend_from_slice(&0_u16.to_le_bytes());
            record.extend_from_slice(&0_u16.to_le_bytes());
            record.extend_from_slice(&0_u16.to_le_bytes());
            record.extend_from_slice(&(entry.attributes & 0xFF).to_le_bytes());
            record.extend_from_slice(
                &(if needs64 {
                    u32::MAX
                } else {
                    entry.offset as u32
                })
                .to_le_bytes(),
            );
            record.extend_from_slice(entry.name.as_bytes());
            record.extend_from_slice(&extra);
            self.put(&record)?;
        }
        let central_size = self.position - central_start;
        let count = entries.len() as u64;
        let needs64 = count >= 0xFFFF
            || central_size >= u64::from(u32::MAX)
            || central_start >= u64::from(u32::MAX);
        if needs64 {
            let end64 = self.position;
            let mut record = Vec::with_capacity(76);
            record.extend_from_slice(&ZIP64_END_SIGNATURE.to_le_bytes());
            record.extend_from_slice(&44_u64.to_le_bytes());
            record.extend_from_slice(&45_u16.to_le_bytes());
            record.extend_from_slice(&45_u16.to_le_bytes());
            record.extend_from_slice(&0_u32.to_le_bytes());
            record.extend_from_slice(&0_u32.to_le_bytes());
            record.extend_from_slice(&count.to_le_bytes());
            record.extend_from_slice(&count.to_le_bytes());
            record.extend_from_slice(&central_size.to_le_bytes());
            record.extend_from_slice(&central_start.to_le_bytes());
            record.extend_from_slice(&ZIP64_LOCATOR_SIGNATURE.to_le_bytes());
            record.extend_from_slice(&0_u32.to_le_bytes());
            record.extend_from_slice(&end64.to_le_bytes());
            record.extend_from_slice(&1_u32.to_le_bytes());
            self.put(&record)?;
        }
        let mut end = Vec::with_capacity(22);
        end.extend_from_slice(&END_SIGNATURE.to_le_bytes());
        end.extend_from_slice(&0_u16.to_le_bytes());
        end.extend_from_slice(&0_u16.to_le_bytes());
        let short_count = if needs64 { 0xFFFF } else { count as u16 };
        end.extend_from_slice(&short_count.to_le_bytes());
        end.extend_from_slice(&short_count.to_le_bytes());
        end.extend_from_slice(
            &(if needs64 {
                u32::MAX
            } else {
                central_size as u32
            })
            .to_le_bytes(),
        );
        end.extend_from_slice(
            &(if needs64 {
                u32::MAX
            } else {
                central_start as u32
            })
            .to_le_bytes(),
        );
        end.extend_from_slice(&0_u16.to_le_bytes());
        self.put(&end)?;
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        Ok((entries, self.position))
    }
}

// --------------------------------------------------------------- verify

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(bytes: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
}

/// What reading an archive back found for one entry.
pub struct Checked {
    pub name: String,
    pub crc: u32,
    pub size: u64,
}

/// Reads an archive back: its central directory, and every entry inflated
/// again with its CRC and size checked. Says what is wrong otherwise.
pub fn verify(path: &std::path::Path, deadline: &dyn Fn() -> bool) -> Result<Vec<Checked>, String> {
    let mut file = File::open(path).map_err(|_| "the archive could not be opened".to_string())?;
    let length = file
        .metadata()
        .map_err(|_| "the archive could not be read".to_string())?
        .len();
    let tail_length = length.min(66_000);
    file.seek(SeekFrom::Start(length - tail_length))
        .map_err(|_| "the archive could not be read")?;
    let mut tail = vec![0_u8; tail_length as usize];
    file.read_exact(&mut tail)
        .map_err(|_| "the archive could not be read")?;
    let end = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|at| u32_at(&tail, *at) == Some(END_SIGNATURE))
        .ok_or("the archive has no end record")?;
    let mut count = u64::from(u16_at(&tail, end + 10).ok_or("bad end record")?);
    let mut central_size = u64::from(u32_at(&tail, end + 12).ok_or("bad end record")?);
    let mut central_start = u64::from(u32_at(&tail, end + 16).ok_or("bad end record")?);
    if count == 0xFFFF
        || central_size == u64::from(u32::MAX)
        || central_start == u64::from(u32::MAX)
    {
        let locator = end.checked_sub(20).ok_or("bad ZIP64 locator")?;
        if u32_at(&tail, locator) != Some(ZIP64_LOCATOR_SIGNATURE) {
            return Err("bad ZIP64 locator".to_string());
        }
        let end64 = u64_at(&tail, locator + 8).ok_or("bad ZIP64 locator")?;
        file.seek(SeekFrom::Start(end64))
            .map_err(|_| "the archive could not be read")?;
        let mut record = [0_u8; 56];
        file.read_exact(&mut record)
            .map_err(|_| "the archive could not be read")?;
        if u32_at(&record, 0) != Some(ZIP64_END_SIGNATURE) {
            return Err("bad ZIP64 end record".to_string());
        }
        count = u64_at(&record, 32).ok_or("bad ZIP64 end record")?;
        central_size = u64_at(&record, 40).ok_or("bad ZIP64 end record")?;
        central_start = u64_at(&record, 48).ok_or("bad ZIP64 end record")?;
    }
    if central_start + central_size > length || central_size > 1 << 32 {
        return Err("the central directory lies outside the archive".to_string());
    }
    file.seek(SeekFrom::Start(central_start))
        .map_err(|_| "the archive could not be read")?;
    let mut central = vec![0_u8; central_size as usize];
    file.read_exact(&mut central)
        .map_err(|_| "the archive could not be read")?;

    let mut entries = Vec::new();
    let mut at = 0;
    for _ in 0..count {
        if u32_at(&central, at) != Some(CENTRAL_SIGNATURE) {
            return Err("a central directory record is damaged".to_string());
        }
        let method = u16_at(&central, at + 10).ok_or("damaged record")?;
        let crc = u32_at(&central, at + 16).ok_or("damaged record")?;
        let mut compressed = u64::from(u32_at(&central, at + 20).ok_or("damaged record")?);
        let mut size = u64::from(u32_at(&central, at + 24).ok_or("damaged record")?);
        let name_length = usize::from(u16_at(&central, at + 28).ok_or("damaged record")?);
        let extra_length = usize::from(u16_at(&central, at + 30).ok_or("damaged record")?);
        let comment_length = usize::from(u16_at(&central, at + 32).ok_or("damaged record")?);
        let mut offset = u64::from(u32_at(&central, at + 42).ok_or("damaged record")?);
        let name = String::from_utf8(
            central
                .get(at + 46..at + 46 + name_length)
                .ok_or("damaged record")?
                .to_vec(),
        )
        .map_err(|_| "a name is not UTF-8")?;
        let extra = central
            .get(at + 46 + name_length..at + 46 + name_length + extra_length)
            .ok_or("damaged record")?;
        let mut position = 0;
        while position + 4 <= extra.len() {
            let id = u16_at(extra, position).unwrap_or(0);
            let field = usize::from(u16_at(extra, position + 2).unwrap_or(0));
            if id == 1 {
                let mut inner = position + 4;
                if size == u64::from(u32::MAX) {
                    size = u64_at(extra, inner).ok_or("damaged ZIP64 field")?;
                    inner += 8;
                }
                if compressed == u64::from(u32::MAX) {
                    compressed = u64_at(extra, inner).ok_or("damaged ZIP64 field")?;
                    inner += 8;
                }
                if offset == u64::from(u32::MAX) {
                    offset = u64_at(extra, inner).ok_or("damaged ZIP64 field")?;
                }
            }
            position += 4 + field;
        }
        entries.push((name, method, crc, compressed, size, offset));
        at += 46 + name_length + extra_length + comment_length;
    }

    let mut reader = BufReader::with_capacity(1024 * 1024, file);
    let mut checked = Vec::with_capacity(entries.len());
    for (name, method, crc, compressed, size, offset) in entries {
        if deadline() {
            return Err("out of time while checking the archive".to_string());
        }
        reader
            .seek(SeekFrom::Start(offset))
            .map_err(|_| "the archive could not be read")?;
        let mut header = [0_u8; 30];
        reader
            .read_exact(&mut header)
            .map_err(|_| format!("{name}: the local header cannot be read"))?;
        if u32_at(&header, 0) != Some(LOCAL_SIGNATURE) {
            return Err(format!("{name}: the local header is damaged"));
        }
        let skip = u64::from(u16_at(&header, 26).unwrap_or(0))
            + u64::from(u16_at(&header, 28).unwrap_or(0));
        reader
            .seek_relative(skip as i64)
            .map_err(|_| "the archive could not be read")?;
        let mut found = Crc::new();
        let mut produced = 0_u64;
        match method {
            METHOD_STORED => {
                let mut left = compressed;
                let mut buffer = vec![0_u8; 256 * 1024];
                while left > 0 {
                    let take = left.min(buffer.len() as u64) as usize;
                    reader
                        .read_exact(&mut buffer[..take])
                        .map_err(|_| format!("{name}: the data is cut short"))?;
                    found.update(&buffer[..take]);
                    produced += take as u64;
                    left -= take as u64;
                }
            }
            METHOD_DEFLATED => {
                let mut inflater = Inflater::new((&mut reader).take(compressed));
                let mut sink = |piece: &[u8]| {
                    found.update(piece);
                };
                inflater
                    .run(&mut sink)
                    .ok_or_else(|| format!("{name}: the compressed data is damaged"))?;
                produced = inflater.produced;
            }
            _ => return Err(format!("{name}: an unknown compression method")),
        }
        if produced != size || found.value() != crc {
            return Err(format!("{name}: the data does not match its checksum"));
        }
        checked.push(Checked { name, crc, size });
    }
    Ok(checked)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inflate_all(stream: &[u8]) -> Option<Vec<u8>> {
        let mut source = stream;
        let mut inflater = Inflater::new((&mut source).take(stream.len() as u64));
        let mut out = Vec::new();
        let mut sink = |piece: &[u8]| out.extend_from_slice(piece);
        inflater.run(&mut sink)?;
        Some(out)
    }

    fn round_trip(data: &[u8], piece: usize) -> usize {
        let mut deflater = Deflater::new();
        let mut stream = Vec::new();
        for chunk in data.chunks(piece.max(1)) {
            stream.extend(deflater.push(chunk));
        }
        stream.extend(deflater.finish());
        assert_eq!(inflate_all(&stream).expect("inflates"), data);
        // Also with the inflater that reads Git objects, as a second opinion.
        let mut zlib = vec![0x78, 0x9C];
        zlib.extend_from_slice(&stream);
        assert_eq!(
            crate::gitobject::inflate(&zlib, data.len() + 1).expect("inflates"),
            data
        );
        stream.len()
    }

    #[test]
    fn compresses_and_inflates_back_exactly() {
        round_trip(b"", 7);
        round_trip(b"a", 1);
        let text = "the quick brown fox jumps over the lazy dog\n".repeat(20_000);
        let size = round_trip(text.as_bytes(), 100_000);
        assert!(size < text.len() / 20, "{size} of {}", text.len());
        let mut state = 7_u32;
        let noise: Vec<u8> = (0..700_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        let size = round_trip(&noise, 300_000);
        assert!(size < noise.len() + noise.len() / 100, "{size}");
        let mut mixed = noise[..50_000].to_vec();
        mixed.extend_from_slice(&text.as_bytes()[..400_000]);
        mixed.extend(std::iter::repeat_n(0_u8, 300_000));
        round_trip(&mixed, 1 << 20);
    }

    #[test]
    fn many_entries_use_zip64_records_and_read_back() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("tmp");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(format!("zip64-{}.zip", std::process::id()));
        let mut writer = Writer::create(File::create(&path).unwrap());
        let mut payload: &[u8] = b"hello hello hello hello";
        let file = NewFile {
            name: "top/file.txt",
            expected: 23,
            compress: true,
            times: [0; 3],
            attributes: 0,
        };
        writer.add_file(&file, &mut payload, &|| false).unwrap();
        for index in 0..70_000 {
            writer
                .add_directory(&format!("top/d{index}"), [0; 3], 0)
                .unwrap();
        }
        let (entries, _) = writer.finish().unwrap();
        assert_eq!(entries.len(), 70_001);
        let checked = verify(&path, &|| false).unwrap();
        assert_eq!(checked.len(), 70_001);
        assert_eq!(checked[0].size, 23);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn crc_matches_the_standard_check_value() {
        let mut crc = Crc::new();
        crc.update(b"123456789");
        assert_eq!(crc.value(), 0xCBF4_3926);
    }

    #[test]
    fn dos_times_are_civil_dates() {
        // 2026-01-01 12:34:56 UTC.
        let unix = 1_767_270_896_u64;
        let (time, date) = dos_fields((unix + 11_644_473_600) * 10_000_000);
        assert_eq!(date >> 9, 2026 - 1980);
        assert_eq!((date >> 5) & 0xF, 1);
        assert_eq!(date & 0x1F, 1);
        assert_eq!(time >> 11, 12);
        assert_eq!((time >> 5) & 0x3F, 34);
        assert_eq!((time & 0x1F) * 2, 56);
    }
}
