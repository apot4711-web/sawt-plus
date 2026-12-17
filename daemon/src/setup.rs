//! Hidden `sawt setup` helper used by the Windows installer and pure-Rust
//! support code (ZIP reader, RFC 1951 DEFLATE, CRC32, official URL/metadata
//! parsing). The pure parts compile on every target and are unit-tested on
//! Linux; downloading, Authenticode verification and UAC elevation live in
//! `win_setup.c` and are only built for Windows.

use crate::crypto;
use crate::requirements;
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub const ANDROID_REPO_XML_URL: &str = "https://dl.google.com/android/repository/repository2-4.xml";
pub const PLATFORM_TOOLS_ARCHIVE_BASE: &str = "https://dl.google.com/android/repository/";
pub const VBCABLE_DOWNLOAD_BASE: &str = "https://download.vb-audio.com/Download_CABLE/";
pub const VBCABLE_FALLBACK_PACK: &str = "VBCABLE_Driver_Pack46.zip";
pub const GOOGLE_SIGNER: &str = "Google LLC";
pub const VBCABLE_SIGNER: &str = "BUREL VINCENT";

pub const MAX_XML_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_PLATFORM_TOOLS_ZIP_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_HTML_BYTES: u64 = 2 * 1024 * 1024;
pub const MIN_VBCABLE_ZIP_BYTES: u64 = 100 * 1024;
pub const MAX_VBCABLE_ZIP_BYTES: u64 = 20 * 1024 * 1024;
pub const MAX_ENTRY_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 4096;

pub const ALLOWED_HOSTS: [&str; 5] = [
    "dl.google.com",
    "developer.android.com",
    "vb-audio.com",
    "download.vb-audio.com",
    "shop.vb-audio.com",
];

pub mod codes {
    pub const USB_NETWORK: &str = "usb_network";
    pub const USB_INTEGRITY: &str = "usb_integrity";
    pub const USB_STRUCTURE: &str = "usb_structure";
    pub const USB_EXTRACT: &str = "usb_extract";
    pub const USB_WRITE: &str = "usb_write";
    pub const VBCABLE_PAGE: &str = "vbcable_page";
    pub const VBCABLE_NETWORK: &str = "vbcable_network";
    pub const VBCABLE_STRUCTURE: &str = "vbcable_structure";
    pub const VBCABLE_SIGNATURE: &str = "vbcable_signature";
    pub const VBCABLE_LAUNCH: &str = "vbcable_launch";
    pub const VBCABLE_UAC_CANCELLED: &str = "vbcable_uac_cancelled";
    pub const VBCABLE_FAILED: &str = "vbcable_failed";
}

/// Lower-case hex SHA-1 used for Platform-Tools XML checksum verification.
pub fn sha1_hex(data: &[u8]) -> String {
    crypto::hex_lower(&crypto::sha1(data))
}

// ---------------------------------------------------------------------------
// Official URL and page metadata helpers
// ---------------------------------------------------------------------------

/// Accept only HTTPS URLs on the documented official hosts, with no userinfo,
/// port or traversal.
pub fn is_allowed_official_url(url: &str) -> bool {
    let rest = match url.strip_prefix("https://") {
        Some(v) => v,
        None => return false,
    };
    if !url.bytes().all(|b| b.is_ascii_graphic()) || url.contains("..") {
        return false;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let host = &rest[..end];
    if host.is_empty() || host.contains('@') || host.contains(':') {
        return false;
    }
    ALLOWED_HOSTS
        .iter()
        .any(|allowed| host.eq_ignore_ascii_case(allowed))
}

pub fn is_valid_vb_pack_name(name: &str) -> bool {
    let digits = match name
        .strip_prefix("VBCABLE_Driver_Pack")
        .and_then(|s| s.strip_suffix(".zip"))
    {
        Some(v) => v,
        None => return false,
    };
    !digits.is_empty() && digits.len() <= 9 && digits.bytes().all(|b| b.is_ascii_digit())
}

pub fn vb_pack_download_url(name: &str) -> Option<String> {
    if !is_valid_vb_pack_name(name) {
        return None;
    }
    let url = format!("{VBCABLE_DOWNLOAD_BASE}{name}");
    if is_allowed_official_url(&url) {
        Some(url)
    } else {
        None
    }
}

/// Find every `VBCABLE_Driver_Pack<digits>.zip` mention in the product page
/// (the page can list an older pack first) and return the highest numeric pack.
pub fn parse_best_vb_pack_name(html: &[u8]) -> Option<String> {
    const PREFIX: &[u8] = b"VBCABLE_Driver_Pack";
    let mut best: Option<(u64, String)> = None;
    let mut i = 0usize;
    while i + PREFIX.len() <= html.len() {
        if &html[i..i + PREFIX.len()] != PREFIX {
            i += 1;
            continue;
        }
        let digits_start = i + PREFIX.len();
        let mut j = digits_start;
        while j < html.len() && html[j].is_ascii_digit() {
            j += 1;
        }
        let digits = &html[digits_start..j];
        if !digits.is_empty() && digits.len() <= 9 && html[j..].starts_with(b".zip") {
            if let Ok(name_digits) = std::str::from_utf8(digits) {
                if let Ok(value) = name_digits.parse::<u64>() {
                    let name = format!("VBCABLE_Driver_Pack{name_digits}.zip");
                    let replace = match &best {
                        None => true,
                        Some((cur, _)) => value > *cur,
                    };
                    if replace {
                        best = Some((value, name));
                    }
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    best.map(|(_, name)| name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformToolsRelease {
    pub version: String,
    pub size: u64,
    pub sha1: String,
    pub file_name: String,
}

struct TagBlock<'a> {
    open: &'a str,
    inner: &'a str,
}

fn find_tag_blocks<'a>(xml: &'a str, tag: &str) -> Vec<TagBlock<'a>> {
    let mut out = Vec::new();
    let bytes = xml.as_bytes();
    let mut pos = 0usize;
    let open_prefix = format!("<{tag}");
    while let Some(rel) = xml[pos..].find(&open_prefix) {
        let start = pos + rel;
        let after = start + open_prefix.len();
        match bytes.get(after) {
            Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/') => {}
            _ => {
                pos = after;
                continue;
            }
        }
        let open_end = match xml[after..].find('>') {
            Some(v) => after + v + 1,
            None => break,
        };
        let open = &xml[start..open_end];
        let self_closing = open.trim_end().ends_with("/>");
        if self_closing {
            out.push(TagBlock { open, inner: "" });
            pos = open_end;
            continue;
        }
        let close = format!("</{tag}>");
        match xml[open_end..].find(&close) {
            Some(v) => {
                let inner_end = open_end + v;
                out.push(TagBlock {
                    open,
                    inner: &xml[open_end..inner_end],
                });
                pos = inner_end + close.len();
            }
            None => break,
        }
    }
    out
}

fn tag_text(xml: &str, tag: &str) -> Option<String> {
    find_tag_blocks(xml, tag)
        .into_iter()
        .next()
        .map(|b| b.inner.trim().to_string())
}

fn attr_value(open_tag: &str, name: &str) -> Option<String> {
    let bytes = open_tag.as_bytes();
    let mut i = 1usize;
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/'
    {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' || bytes[i] == b'/' {
            break;
        }
        let key_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
            && bytes[i] != b'/'
        {
            i += 1;
        }
        let key = &open_tag[key_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let value = if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            let val_start = i;
            while i < bytes.len() && bytes[i] != quote {
                i += 1;
            }
            let val = &open_tag[val_start..i];
            if i < bytes.len() {
                i += 1;
            }
            val
        } else {
            let val_start = i;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && bytes[i] != b'>'
                && bytes[i] != b'/'
            {
                i += 1;
            }
            &open_tag[val_start..i]
        };
        if key == name {
            return Some(value.to_string());
        }
    }
    None
}

fn parse_revision(block: &str) -> Option<(u64, u64, u64)> {
    let rev = find_tag_blocks(block, "revision").into_iter().next()?;
    let major = tag_text(rev.inner, "major")?.parse().ok()?;
    let minor = tag_text(rev.inner, "minor")?.parse().ok()?;
    let micro = tag_text(rev.inner, "micro")?.parse().ok()?;
    Some((major, minor, micro))
}

fn parse_windows_archive(package: &str) -> Option<(u64, String, String)> {
    for archive in find_tag_blocks(package, "archive") {
        let host = match tag_text(archive.inner, "host-os") {
            Some(v) => v,
            None => continue,
        };
        if host != "windows" {
            continue;
        }
        let complete = find_tag_blocks(archive.inner, "complete")
            .into_iter()
            .next()
            .map(|b| b.inner)
            .unwrap_or(archive.inner);
        let size: u64 = tag_text(complete, "size")?.parse().ok()?;
        let checksum_block = find_tag_blocks(complete, "checksum").into_iter().next()?;
        let kind = attr_value(checksum_block.open, "type")?;
        if !kind.eq_ignore_ascii_case("sha1") {
            return None;
        }
        let sha1 = checksum_block.inner.trim().to_ascii_lowercase();
        if sha1.len() != 40 || !sha1.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let file_name = tag_text(complete, "url")?;
        if !is_safe_entry_name(&file_name)
            || file_name.contains('/')
            || !file_name.ends_with(".zip")
        {
            return None;
        }
        return Some((size, sha1, file_name));
    }
    None
}

/// Parse the official Android repository XML. Only `<remotePackage
/// path="platform-tools">` entries whose channel is `stable` are considered;
/// the highest revision wins (dev/canary channels are ignored).
pub fn select_platform_tools_stable(xml: &str) -> Result<PlatformToolsRelease, String> {
    let mut channels: HashMap<String, String> = HashMap::new();
    for block in find_tag_blocks(xml, "channel") {
        if let Some(id) = attr_value(block.open, "id") {
            channels.insert(id, block.inner.trim().to_string());
        }
    }
    if channels.is_empty() {
        return Err("no channel definitions in repository XML".to_string());
    }
    let mut best: Option<(u64, u64, u64, PlatformToolsRelease)> = None;
    for package in find_tag_blocks(xml, "remotePackage") {
        if attr_value(package.open, "path").as_deref() != Some("platform-tools") {
            continue;
        }
        let channel_ref = match find_tag_blocks(package.inner, "channelRef")
            .into_iter()
            .next()
            .and_then(|b| attr_value(b.open, "ref"))
        {
            Some(v) => v,
            None => continue,
        };
        let channel_name = match channels.get(&channel_ref) {
            Some(v) => v.as_str(),
            None => continue,
        };
        if channel_name != "stable" {
            continue;
        }
        let rev = match parse_revision(package.inner) {
            Some(v) => v,
            None => continue,
        };
        let (size, sha1, file_name) = match parse_windows_archive(package.inner) {
            Some(v) => v,
            None => continue,
        };
        let release = PlatformToolsRelease {
            version: format!("{}.{}.{}", rev.0, rev.1, rev.2),
            size,
            sha1,
            file_name,
        };
        let replace = match &best {
            None => true,
            Some((maj, min, mic, _)) => rev > (*maj, *min, *mic),
        };
        if replace {
            best = Some((rev.0, rev.1, rev.2, release));
        }
    }
    best.map(|(_, _, _, release)| release)
        .ok_or_else(|| "no stable platform-tools package with a windows archive".to_string())
}

// ---------------------------------------------------------------------------
// Result key=value helpers
// ---------------------------------------------------------------------------

pub fn sanitize_kv_value(value: &str) -> String {
    value
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect()
}

pub fn format_result_lines(lines: &[(&str, String)]) -> String {
    let mut out = String::new();
    for (key, value) in lines {
        out.push_str(key);
        out.push('=');
        out.push_str(&sanitize_kv_value(value));
        out.push('\n');
    }
    out
}

// ---------------------------------------------------------------------------
// CRC32, DEFLATE and ZIP
// ---------------------------------------------------------------------------

pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            let mask = (c & 1).wrapping_neg();
            c = (c >> 1) ^ (0xEDB8_8320 & mask);
        }
        *slot = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ZipError {
    Format(String),
    UnsafeName(String),
    Unsupported(String),
    SizeLimit(String),
    Inflate(String),
    CrcMismatch(String),
    Io(String),
}

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ZipError::Format(m)
            | ZipError::UnsafeName(m)
            | ZipError::Unsupported(m)
            | ZipError::SizeLimit(m)
            | ZipError::Inflate(m)
            | ZipError::CrcMismatch(m)
            | ZipError::Io(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for ZipError {}

pub fn is_safe_entry_name(name: &str) -> bool {
    if name.is_empty()
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains('\\')
        || name.contains(':')
        || name.contains('\0')
    {
        return false;
    }
    let body = name.strip_suffix('/').unwrap_or(name);
    if body.is_empty() {
        return false;
    }
    for part in body.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return false;
        }
        if part.ends_with(' ') || part.ends_with('.') {
            return false;
        }
        if part
            .chars()
            .any(|c| (c as u32) < 0x20 || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        {
            return false;
        }
    }
    true
}

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bitbuf: u64,
    bitcnt: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            bitbuf: 0,
            bitcnt: 0,
        }
    }

    fn read_bits(&mut self, n: u32) -> Result<u32, ZipError> {
        if n == 0 {
            return Ok(0);
        }
        while self.bitcnt < n {
            if self.pos >= self.data.len() {
                return Err(ZipError::Inflate("unexpected end of deflate stream".into()));
            }
            self.bitbuf |= (self.data[self.pos] as u64) << self.bitcnt;
            self.pos += 1;
            self.bitcnt += 8;
        }
        let mask = (1u64 << n) - 1;
        let value = (self.bitbuf & mask) as u32;
        self.bitbuf >>= n;
        self.bitcnt -= n;
        Ok(value)
    }

    fn align_byte(&mut self) {
        let drop = self.bitcnt % 8;
        self.bitbuf >>= drop;
        self.bitcnt -= drop;
    }

    fn read_aligned_bytes(&mut self, n: usize) -> Result<Vec<u8>, ZipError> {
        self.align_byte();
        let mut out = Vec::with_capacity(n);
        while self.bitcnt >= 8 && out.len() < n {
            out.push((self.bitbuf & 0xFF) as u8);
            self.bitbuf >>= 8;
            self.bitcnt -= 8;
        }
        let need = n - out.len();
        if self.pos + need > self.data.len() {
            return Err(ZipError::Inflate("stored block past end of stream".into()));
        }
        out.extend_from_slice(&self.data[self.pos..self.pos + need]);
        self.pos += need;
        Ok(out)
    }
}

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn from_lengths(lengths: &[u8]) -> Result<Self, ZipError> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len as usize > 15 {
                return Err(ZipError::Inflate("invalid Huffman code length".into()));
            }
            if len > 0 {
                counts[len as usize] = counts[len as usize]
                    .checked_add(1)
                    .ok_or_else(|| ZipError::Inflate("too many Huffman codes".into()))?;
            }
        }
        let mut left: i32 = 1;
        for &count in counts.iter().skip(1) {
            left <<= 1;
            left -= count as i32;
            if left < 0 {
                return Err(ZipError::Inflate(
                    "over-subscribed Huffman code lengths".into(),
                ));
            }
        }
        let mut offsets = [0usize; 16];
        let mut total = 0usize;
        for len in 1..16 {
            offsets[len] = total;
            total += counts[len] as usize;
        }
        let mut symbols = vec![0u16; total];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = offsets[len as usize];
                symbols[idx] = sym as u16;
                offsets[len as usize] += 1;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, br: &mut BitReader<'_>) -> Result<u16, ZipError> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index = 0usize;
        for len in 1..=15 {
            code |= br.read_bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                let off = (code - first) as usize;
                return self
                    .symbols
                    .get(index + off)
                    .copied()
                    .ok_or_else(|| ZipError::Inflate("invalid Huffman symbol index".into()));
            }
            index += count as usize;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(ZipError::Inflate("invalid Huffman code".into()))
    }
}

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn inflate_block(
    br: &mut BitReader<'_>,
    lit_tree: &Huffman,
    dist_tree: &Huffman,
    out: &mut Vec<u8>,
    max_out: usize,
) -> Result<(), ZipError> {
    loop {
        let sym = lit_tree.decode(br)?;
        if sym < 256 {
            if out.len() >= max_out {
                return Err(ZipError::SizeLimit(
                    "deflate output exceeds size limit".into(),
                ));
            }
            out.push(sym as u8);
        } else if sym == 256 {
            return Ok(());
        } else {
            let li = sym as usize - 257;
            if li >= LEN_BASE.len() {
                return Err(ZipError::Inflate("invalid deflate length symbol".into()));
            }
            let len = LEN_BASE[li] as usize + br.read_bits(LEN_EXTRA[li] as u32)? as usize;
            let dsym = dist_tree.decode(br)? as usize;
            if dsym >= DIST_BASE.len() {
                return Err(ZipError::Inflate("invalid deflate distance symbol".into()));
            }
            let dist = DIST_BASE[dsym] as usize + br.read_bits(DIST_EXTRA[dsym] as u32)? as usize;
            if dist == 0 || dist > out.len() {
                return Err(ZipError::Inflate(
                    "deflate distance points before output".into(),
                ));
            }
            if out.len().saturating_add(len) > max_out {
                return Err(ZipError::SizeLimit(
                    "deflate output exceeds size limit".into(),
                ));
            }
            for _ in 0..len {
                let b = out[out.len() - dist];
                out.push(b);
            }
        }
    }
}

/// Inflate a raw RFC 1951 DEFLATE stream (no zlib/gzip wrapper).
pub fn inflate_raw(input: &[u8], max_out: usize) -> Result<Vec<u8>, ZipError> {
    let mut br = BitReader::new(input);
    let mut out = Vec::new();
    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                let len = br.read_bits(16)? as usize;
                let nlen = br.read_bits(16)? as usize;
                if (len ^ 0xFFFF) != nlen {
                    return Err(ZipError::Inflate("stored block length mismatch".into()));
                }
                if out.len().saturating_add(len) > max_out {
                    return Err(ZipError::SizeLimit(
                        "deflate output exceeds size limit".into(),
                    ));
                }
                let bytes = br.read_aligned_bytes(len)?;
                out.extend_from_slice(&bytes);
            }
            1 => {
                let mut lit_lengths = vec![0u8; 288];
                for (i, len) in lit_lengths.iter_mut().enumerate() {
                    *len = match i {
                        0..=143 => 8,
                        144..=255 => 9,
                        256..=279 => 7,
                        _ => 8,
                    };
                }
                let dist_lengths = [5u8; 32];
                let lit = Huffman::from_lengths(&lit_lengths)?;
                let dist = Huffman::from_lengths(&dist_lengths)?;
                inflate_block(&mut br, &lit, &dist, &mut out, max_out)?;
            }
            2 => {
                let hlit = br.read_bits(5)? as usize + 257;
                let hdist = br.read_bits(5)? as usize + 1;
                let hclen = br.read_bits(4)? as usize + 4;
                if hlit > 286 || hdist > 30 {
                    return Err(ZipError::Inflate("invalid dynamic Huffman header".into()));
                }
                let mut cl_lengths = [0u8; 19];
                for &idx in CL_ORDER.iter().take(hclen) {
                    cl_lengths[idx] = br.read_bits(3)? as u8;
                }
                let cl_tree = Huffman::from_lengths(&cl_lengths)?;
                let total = hlit + hdist;
                let mut lengths: Vec<u8> = Vec::with_capacity(total);
                while lengths.len() < total {
                    let sym = cl_tree.decode(&mut br)?;
                    match sym {
                        0..=15 => lengths.push(sym as u8),
                        16 => {
                            let prev = *lengths.last().ok_or_else(|| {
                                ZipError::Inflate("repeat code with no previous length".into())
                            })?;
                            let rep = br.read_bits(2)? as usize + 3;
                            lengths.extend(std::iter::repeat_n(prev, rep));
                        }
                        17 => {
                            let rep = br.read_bits(3)? as usize + 3;
                            lengths.extend(std::iter::repeat_n(0, rep));
                        }
                        18 => {
                            let rep = br.read_bits(7)? as usize + 11;
                            lengths.extend(std::iter::repeat_n(0, rep));
                        }
                        _ => return Err(ZipError::Inflate("invalid code-length symbol".into())),
                    }
                    if lengths.len() > total {
                        return Err(ZipError::Inflate("dynamic Huffman lengths overflow".into()));
                    }
                }
                let lit = Huffman::from_lengths(&lengths[..hlit])?;
                let dist = Huffman::from_lengths(&lengths[hlit..])?;
                inflate_block(&mut br, &lit, &dist, &mut out, max_out)?;
            }
            _ => return Err(ZipError::Inflate("reserved deflate block type".into())),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub name: String,
    pub method: u16,
    pub crc32: u32,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub data_offset: usize,
}

#[derive(Clone, Debug)]
pub struct ExtractedFile {
    pub entry_name: String,
    pub path: PathBuf,
    pub size: usize,
    pub crc32: u32,
}

pub struct ZipArchive<'a> {
    data: &'a [u8],
    entries: Vec<ZipEntry>,
}

fn read_u16(data: &[u8], off: usize) -> Result<u16, ZipError> {
    let bytes = data
        .get(off..off + 2)
        .ok_or_else(|| ZipError::Format("zip field out of bounds".into()))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], off: usize) -> Result<u32, ZipError> {
    let bytes = data
        .get(off..off + 4)
        .ok_or_else(|| ZipError::Format("zip field out of bounds".into()))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

impl<'a> ZipArchive<'a> {
    pub fn new(data: &'a [u8]) -> Result<Self, ZipError> {
        if data.len() < 22 {
            return Err(ZipError::Format("file is too small to be a zip".into()));
        }
        let min_eocd = data.len().saturating_sub(22 + 65535);
        let mut eocd = None;
        for i in (min_eocd..=data.len() - 22).rev() {
            if data[i..i + 4] == [0x50, 0x4B, 0x05, 0x06] {
                let comment_len = read_u16(data, i + 20)? as usize;
                if i + 22 + comment_len == data.len() {
                    eocd = Some(i);
                    break;
                }
            }
        }
        let eocd = eocd.ok_or_else(|| ZipError::Format("zip end record not found".into()))?;
        let disk = read_u16(data, eocd + 4)?;
        let cd_disk = read_u16(data, eocd + 6)?;
        let entries_disk = read_u16(data, eocd + 8)?;
        let entries_total = read_u16(data, eocd + 10)?;
        let cd_size = read_u32(data, eocd + 12)? as usize;
        let cd_offset = read_u32(data, eocd + 16)? as usize;
        if disk != 0 || cd_disk != 0 || entries_disk != entries_total {
            return Err(ZipError::Unsupported(
                "multi-disk zip archives are not supported".into(),
            ));
        }
        if entries_total == 0xFFFF || cd_size == 0xFFFF_FFFF || cd_offset == 0xFFFF_FFFF {
            return Err(ZipError::Unsupported(
                "zip64 archives are not supported".into(),
            ));
        }
        if entries_total as usize > MAX_ZIP_ENTRIES {
            return Err(ZipError::SizeLimit("too many zip entries".into()));
        }
        let cd_end = cd_offset
            .checked_add(cd_size)
            .ok_or_else(|| ZipError::Format("central directory overflow".into()))?;
        if cd_end > data.len() || cd_offset > eocd {
            return Err(ZipError::Format(
                "central directory outside file bounds".into(),
            ));
        }
        let mut pos = cd_offset;
        let mut entries = Vec::with_capacity(entries_total as usize);
        for _ in 0..entries_total {
            if read_u32(data, pos)? != 0x0201_4B50 {
                return Err(ZipError::Format(
                    "invalid central directory entry signature".into(),
                ));
            }
            let flags = read_u16(data, pos + 8)?;
            let method = read_u16(data, pos + 10)?;
            let crc = read_u32(data, pos + 16)?;
            let comp_size = read_u32(data, pos + 20)? as u64;
            let uncomp_size = read_u32(data, pos + 24)? as u64;
            let name_len = read_u16(data, pos + 28)? as usize;
            let extra_len = read_u16(data, pos + 30)? as usize;
            let comment_len = read_u16(data, pos + 32)? as usize;
            let local_off = read_u32(data, pos + 42)? as usize;
            let name_start = pos + 46;
            let name_end = name_start
                .checked_add(name_len)
                .ok_or_else(|| ZipError::Format("entry name overflow".into()))?;
            let name_bytes = data
                .get(name_start..name_end)
                .ok_or_else(|| ZipError::Format("entry name out of bounds".into()))?;
            let name = std::str::from_utf8(name_bytes)
                .map_err(|_| ZipError::Format("entry name is not valid UTF-8".into()))?
                .to_string();
            if !is_safe_entry_name(&name) {
                return Err(ZipError::UnsafeName(format!(
                    "unsafe zip entry name rejected: {name}"
                )));
            }
            if flags & 1 != 0 {
                return Err(ZipError::Unsupported(
                    "encrypted zip entries are not supported".into(),
                ));
            }
            if method != 0 && method != 8 {
                return Err(ZipError::Unsupported(format!(
                    "unsupported zip compression method {method} for {name}"
                )));
            }
            if uncomp_size > MAX_ENTRY_BYTES {
                return Err(ZipError::SizeLimit(format!(
                    "zip entry {name} exceeds size limit"
                )));
            }
            if local_off + 30 > data.len() || read_u32(data, local_off)? != 0x0403_4B50 {
                return Err(ZipError::Format(format!(
                    "invalid local header for zip entry {name}"
                )));
            }
            let local_name_len = read_u16(data, local_off + 26)? as usize;
            let local_extra_len = read_u16(data, local_off + 28)? as usize;
            let local_name_start = local_off + 30;
            let local_name_end = local_name_start
                .checked_add(local_name_len)
                .ok_or_else(|| ZipError::Format("local name overflow".into()))?;
            if data.get(local_name_start..local_name_end) != Some(name_bytes) {
                return Err(ZipError::Format(format!(
                    "local and central names differ for {name}"
                )));
            }
            let data_offset = local_name_end
                .checked_add(local_extra_len)
                .ok_or_else(|| ZipError::Format("local data offset overflow".into()))?;
            let data_end = (data_offset as u64)
                .checked_add(comp_size)
                .ok_or_else(|| ZipError::Format("entry data overflow".into()))?;
            if data_end > data.len() as u64 {
                return Err(ZipError::Format(format!(
                    "compressed data for {name} is out of bounds"
                )));
            }
            entries.push(ZipEntry {
                name,
                method,
                crc32: crc,
                comp_size,
                uncomp_size,
                data_offset,
            });
            pos = name_end
                .checked_add(extra_len)
                .and_then(|v| v.checked_add(comment_len))
                .ok_or_else(|| ZipError::Format("central directory overflow".into()))?;
            if pos > cd_end {
                return Err(ZipError::Format(
                    "central directory entry exceeds directory size".into(),
                ));
            }
        }
        Ok(Self { data, entries })
    }

    pub fn entries(&self) -> &[ZipEntry] {
        &self.entries
    }

    pub fn entry(&self, name: &str) -> Option<&ZipEntry> {
        self.entries.iter().find(|e| e.name == name)
    }

    pub fn read_entry_data(&self, entry: &ZipEntry) -> Result<Vec<u8>, ZipError> {
        let start = entry.data_offset;
        let end = start + entry.comp_size as usize;
        let compressed = self
            .data
            .get(start..end)
            .ok_or_else(|| ZipError::Format("entry data out of bounds".into()))?;
        let data = match entry.method {
            0 => {
                if entry.comp_size != entry.uncomp_size {
                    return Err(ZipError::Format(format!(
                        "stored entry {} has mismatched sizes",
                        entry.name
                    )));
                }
                compressed.to_vec()
            }
            8 => {
                let inflated = inflate_raw(compressed, entry.uncomp_size as usize)?;
                if inflated.len() as u64 != entry.uncomp_size {
                    return Err(ZipError::Format(format!(
                        "entry {} inflated to {} bytes, expected {}",
                        entry.name,
                        inflated.len(),
                        entry.uncomp_size
                    )));
                }
                inflated
            }
            other => {
                return Err(ZipError::Unsupported(format!(
                    "unsupported compression method {other}"
                )))
            }
        };
        let actual = crc32(&data);
        if actual != entry.crc32 {
            return Err(ZipError::CrcMismatch(format!(
                "CRC mismatch for {} (got {actual:08x}, expected {:08x})",
                entry.name, entry.crc32
            )));
        }
        Ok(data)
    }

    /// Extract selected entries to `dest`, mapping each archive entry name to
    /// a safe relative output path (for example `("platform-tools/adb.exe",
    /// "adb.exe")`). Every extracted entry is CRC-checked.
    pub fn extract_selected(
        &self,
        dest: &Path,
        selections: &[(&str, &str)],
    ) -> Result<Vec<ExtractedFile>, ZipError> {
        fs::create_dir_all(dest).map_err(|e| ZipError::Io(e.to_string()))?;
        let mut out = Vec::new();
        for &(entry_name, out_rel) in selections {
            if !is_safe_entry_name(out_rel) || out_rel.ends_with('/') {
                return Err(ZipError::UnsafeName(format!(
                    "unsafe output path rejected: {out_rel}"
                )));
            }
            let entry = self.entry(entry_name).ok_or_else(|| {
                ZipError::Format(format!("required zip entry missing: {entry_name}"))
            })?;
            if entry.name.ends_with('/') {
                return Err(ZipError::Format(format!(
                    "{entry_name} is a directory, not a file"
                )));
            }
            let data = self.read_entry_data(entry)?;
            let path = dest.join(out_rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| ZipError::Io(e.to_string()))?;
            }
            fs::write(&path, &data).map_err(|e| ZipError::Io(e.to_string()))?;
            out.push(ExtractedFile {
                entry_name: entry.name.clone(),
                path,
                size: data.len(),
                crc32: entry.crc32,
            });
        }
        Ok(out)
    }

    /// Extract every safe file entry (skipping directory entries) to `dest`,
    /// verifying SHA-free ZIP CRC32 for every file and enforcing size limits.
    pub fn extract_all_safe(&self, dest: &Path) -> Result<Vec<ExtractedFile>, ZipError> {
        let mut total = 0u64;
        for entry in &self.entries {
            if !is_safe_entry_name(&entry.name) {
                return Err(ZipError::UnsafeName(format!(
                    "unsafe zip entry name rejected: {}",
                    entry.name
                )));
            }
            total = total.saturating_add(entry.uncomp_size);
            if total > MAX_TOTAL_BYTES {
                return Err(ZipError::SizeLimit(
                    "zip total uncompressed size exceeds limit".into(),
                ));
            }
        }
        fs::create_dir_all(dest).map_err(|e| ZipError::Io(e.to_string()))?;
        let mut out = Vec::new();
        for entry in &self.entries {
            if entry.name.ends_with('/') {
                fs::create_dir_all(dest.join(&entry.name))
                    .map_err(|e| ZipError::Io(e.to_string()))?;
                continue;
            }
            let data = self.read_entry_data(entry)?;
            let path = dest.join(&entry.name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).map_err(|e| ZipError::Io(e.to_string()))?;
            }
            fs::write(&path, &data).map_err(|e| ZipError::Io(e.to_string()))?;
            out.push(ExtractedFile {
                entry_name: entry.name.clone(),
                path,
                size: data.len(),
                crc32: entry.crc32,
            });
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// CLI entry point
// ---------------------------------------------------------------------------

pub fn cli(args: &[String]) -> i32 {
    let sub = args.first().map(|s| s.as_str()).unwrap_or("");
    match sub {
        "manual-links" => {
            println!(
                "platform_tools_page={}",
                requirements::PLATFORM_TOOLS_PAGE_URL
            );
            println!(
                "platform_tools_download={}",
                requirements::PLATFORM_TOOLS_DOWNLOAD_URL
            );
            println!("android_sdk_terms={}", requirements::ANDROID_SDK_TERMS_URL);
            println!("vbcable_page={}", requirements::VBCABLE_PAGE_URL);
            println!("vbcable_donation={}", requirements::VBCABLE_DONATION_URL);
            0
        }
        #[cfg(windows)]
        "check" => windows_impl::cmd_check(&args[1..]),
        #[cfg(windows)]
        "apply" => windows_impl::cmd_apply(&args[1..]),
        #[cfg(not(windows))]
        "check" | "apply" => {
            eprintln!("sawt setup check/apply is only available on Windows");
            1
        }
        "" | "help" | "--help" | "-h" => {
            eprintln!("usage: sawt setup check|apply|manual-links [options]");
            2
        }
        other => {
            eprintln!("unknown setup subcommand {other:?}");
            2
        }
    }
}

// ---------------------------------------------------------------------------
// Windows runtime (download, Authenticode, UAC, installers)
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod windows_impl {
    use super::*;
    use std::env;
    use std::io;
    use std::os::raw::{c_char, c_int};
    use std::os::windows::ffi::OsStrExt;
    use std::time::{SystemTime, UNIX_EPOCH};

    extern "C" {
        fn sawt_download_url(
            url: *const u16,
            dest: *const u16,
            err: *mut c_char,
            errlen: usize,
        ) -> c_int;
        fn sawt_verify_authenticode(
            path: *const u16,
            expected_subject_substr: *const u16,
            signer_utf8: *mut c_char,
            signer_len: usize,
            err: *mut c_char,
            errlen: usize,
        ) -> c_int;
        fn sawt_shell_execute_runas(
            path: *const u16,
            workdir: *const u16,
            exit_code: *mut u32,
            cancelled: *mut c_int,
            err: *mut c_char,
            errlen: usize,
        ) -> c_int;
    }

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn wide_path(path: &Path) -> Vec<u16> {
        path.as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn c_buf_string(buf: &[c_char]) -> String {
        let bytes: Vec<u8> = buf
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn flag_value(args: &[String], names: &[&str]) -> Option<String> {
        for (i, a) in args.iter().enumerate() {
            for name in names {
                if a == name && i + 1 < args.len() {
                    return Some(args[i + 1].clone());
                }
                if let Some(rest) = a.strip_prefix(&format!("{name}=")) {
                    return Some(rest.to_string());
                }
            }
        }
        None
    }

    fn default_app_dir() -> PathBuf {
        if let Ok(exe) = env::current_exe() {
            if let Some(dir) = exe.parent() {
                return dir.to_path_buf();
            }
        }
        if let Some(local) = env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(local).join("Programs").join("SawtPlus");
        }
        PathBuf::from(".")
    }

    fn write_atomic(path: &Path, content: &str) -> io::Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent)?;
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("result");
        let tmp = path.with_file_name(format!(".{name}.tmp-{}-{stamp}", std::process::id()));
        fs::write(&tmp, content.as_bytes())?;
        match fs::rename(&tmp, path) {
            Ok(()) => Ok(()),
            Err(first_err) => {
                let _ = fs::remove_file(&tmp);
                if path.exists() {
                    fs::remove_file(path)?;
                    fs::write(&tmp, content.as_bytes())?;
                    match fs::rename(&tmp, path) {
                        Ok(()) => Ok(()),
                        Err(second) => {
                            let _ = fs::remove_file(&tmp);
                            Err(second)
                        }
                    }
                } else {
                    Err(first_err)
                }
            }
        }
    }

    fn emit_lines(lines: &[(&str, String)], result_file: Option<&str>) -> io::Result<()> {
        let text = format_result_lines(lines);
        print!("{text}");
        if let Some(path) = result_file {
            write_atomic(Path::new(path), &text)?;
        }
        Ok(())
    }

    struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        fn new(tag: &str) -> Result<Self, String> {
            let base = env::temp_dir();
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            for attempt in 0..100u32 {
                let path = base.join(format!(
                    "sawt-setup-{tag}-{}-{stamp}-{attempt}",
                    std::process::id()
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Ok(Self { path }),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(format!("create temp dir: {e}")),
                }
            }
            Err("could not allocate a unique temp directory".to_string())
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn download(url: &str, dest: &Path) -> Result<(), String> {
        if !is_allowed_official_url(url) {
            return Err(format!("refusing non-official URL host: {url}"));
        }
        let url_w = wide(url);
        let dest_w = wide_path(dest);
        let mut err = vec![0 as c_char; 512];
        let rc = unsafe {
            sawt_download_url(url_w.as_ptr(), dest_w.as_ptr(), err.as_mut_ptr(), err.len())
        };
        if rc != 0 {
            let _ = fs::remove_file(dest);
            let msg = c_buf_string(&err);
            return Err(if msg.is_empty() {
                format!("download failed (code {rc})")
            } else {
                msg
            });
        }
        if !dest.is_file() {
            return Err("download reported success but file is missing".to_string());
        }
        Ok(())
    }

    fn verify_authenticode(path: &Path, expected: &str) -> Result<(i32, String, String), String> {
        let path_w = wide_path(path);
        let expected_w = wide(expected);
        let mut signer = vec![0 as c_char; 512];
        let mut err = vec![0 as c_char; 512];
        let rc = unsafe {
            sawt_verify_authenticode(
                path_w.as_ptr(),
                expected_w.as_ptr(),
                signer.as_mut_ptr(),
                signer.len(),
                err.as_mut_ptr(),
                err.len(),
            )
        };
        Ok((rc, c_buf_string(&signer), c_buf_string(&err)))
    }

    enum LaunchOutcome {
        Exited(u32),
        Cancelled,
    }

    fn shell_execute_runas(path: &Path, workdir: &Path) -> Result<LaunchOutcome, (String, String)> {
        let path_w = wide_path(path);
        let dir_w = wide_path(workdir);
        let mut exit_code: u32 = 0;
        let mut cancelled: c_int = 0;
        let mut err = vec![0 as c_char; 512];
        let rc = unsafe {
            sawt_shell_execute_runas(
                path_w.as_ptr(),
                dir_w.as_ptr(),
                &mut exit_code,
                &mut cancelled,
                err.as_mut_ptr(),
                err.len(),
            )
        };
        let msg = c_buf_string(&err);
        match rc {
            0 => {
                if cancelled != 0 {
                    Ok(LaunchOutcome::Cancelled)
                } else {
                    Ok(LaunchOutcome::Exited(exit_code))
                }
            }
            1 => Ok(LaunchOutcome::Cancelled),
            -1 => Err(("launch".to_string(), msg)),
            _ => Err(("wait".to_string(), msg)),
        }
    }

    fn map_zip_read_error(entry_name: &str, err: ZipError) -> (&'static str, String) {
        match err {
            ZipError::CrcMismatch(m) => (
                codes::USB_INTEGRITY,
                format!("ZIP CRC verification failed for {entry_name}: {m}"),
            ),
            ZipError::Inflate(m) | ZipError::Unsupported(m) | ZipError::Io(m) => (
                codes::USB_EXTRACT,
                format!("could not extract {entry_name}: {m}"),
            ),
            ZipError::Format(m) | ZipError::SizeLimit(m) | ZipError::UnsafeName(m) => (
                codes::USB_STRUCTURE,
                format!("invalid Platform-Tools ZIP ({entry_name}): {m}"),
            ),
        }
    }

    fn fetch_platform_tools_release(
        tmp: &TempDir,
    ) -> Result<PlatformToolsRelease, (&'static str, String)> {
        let xml_path = tmp.path.join("repository2-4.xml");
        download(ANDROID_REPO_XML_URL, &xml_path).map_err(|e| {
            (
                codes::USB_NETWORK,
                format!("could not download official Platform-Tools repository XML: {e}"),
            )
        })?;
        let meta = fs::metadata(&xml_path).map_err(|e| {
            (
                codes::USB_STRUCTURE,
                format!("could not inspect official Platform-Tools repository XML: {e}"),
            )
        })?;
        if meta.len() > MAX_XML_BYTES {
            return Err((
                codes::USB_INTEGRITY,
                format!(
                    "official Platform-Tools repository XML exceeded size limit ({} bytes)",
                    meta.len()
                ),
            ));
        }
        let xml = fs::read_to_string(&xml_path).map_err(|e| {
            (
                codes::USB_STRUCTURE,
                format!("could not read official Platform-Tools repository XML: {e}"),
            )
        })?;
        let rel = select_platform_tools_stable(&xml).map_err(|e| {
            (
                codes::USB_STRUCTURE,
                format!("official Platform-Tools repository XML has no stable Windows entry: {e}"),
            )
        })?;
        if rel.file_name.is_empty()
            || rel.file_name.contains('/')
            || rel.file_name.contains('\\')
            || rel.file_name.contains("..")
            || !rel.file_name.ends_with(".zip")
        {
            return Err((
                codes::USB_STRUCTURE,
                format!(
                    "official Platform-Tools XML archive name is unsafe: {:?}",
                    rel.file_name
                ),
            ));
        }
        let versioned = format!("{}{}", PLATFORM_TOOLS_ARCHIVE_BASE, rel.file_name);
        if !is_allowed_official_url(&versioned) {
            return Err((
                codes::USB_STRUCTURE,
                format!("official Platform-Tools XML archive URL is not allowed: {versioned}"),
            ));
        }
        if rel.size == 0 || rel.size > MAX_PLATFORM_TOOLS_ZIP_BYTES {
            return Err((
                codes::USB_INTEGRITY,
                format!(
                    "official Platform-Tools XML archive size is out of range: {}",
                    rel.size
                ),
            ));
        }
        if rel.sha1.len() != 40 || !rel.sha1.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err((
                codes::USB_STRUCTURE,
                format!(
                    "official Platform-Tools XML SHA-1 is invalid: {:?}",
                    rel.sha1
                ),
            ));
        }
        Ok(rel)
    }

    fn download_verified_platform_tools_zip(
        url: &str,
        label: &str,
        tmp: &TempDir,
        rel: &PlatformToolsRelease,
    ) -> Result<(Vec<u8>, String), (&'static str, String)> {
        let zip_path = tmp.path.join(format!("platform-tools-{label}.zip"));
        download(url, &zip_path).map_err(|e| {
            (
                codes::USB_NETWORK,
                format!("download from {url} failed: {e}"),
            )
        })?;
        let meta = fs::metadata(&zip_path).map_err(|e| {
            (
                codes::USB_STRUCTURE,
                format!("could not inspect downloaded Platform-Tools ZIP: {e}"),
            )
        })?;
        if meta.len() > MAX_PLATFORM_TOOLS_ZIP_BYTES {
            return Err((
                codes::USB_INTEGRITY,
                format!(
                    "Platform-Tools ZIP exceeded size limit ({} bytes)",
                    meta.len()
                ),
            ));
        }
        if meta.len() != rel.size {
            return Err((
                codes::USB_INTEGRITY,
                format!(
                    "Platform-Tools ZIP size {} does not match official stable XML entry {} size {}",
                    meta.len(),
                    rel.version,
                    rel.size
                ),
            ));
        }
        let data = fs::read(&zip_path).map_err(|e| {
            (
                codes::USB_STRUCTURE,
                format!("could not read downloaded Platform-Tools ZIP: {e}"),
            )
        })?;
        if data.len() as u64 != rel.size {
            return Err((
                codes::USB_INTEGRITY,
                format!(
                    "Platform-Tools ZIP read size {} does not match official stable XML size {}",
                    data.len(),
                    rel.size
                ),
            ));
        }
        let sha1 = sha1_hex(&data);
        if sha1 != rel.sha1.to_lowercase() {
            return Err((
                codes::USB_INTEGRITY,
                format!(
                    "Platform-Tools ZIP SHA-1 {sha1} does not match official stable XML entry {} SHA-1 {}",
                    rel.version, rel.sha1
                ),
            ));
        }
        Ok((
            data,
            format!(
                "official XML stable {} size+SHA-1 verified ({} bytes, SHA-1 {} from {})",
                rel.version, rel.size, rel.sha1, rel.file_name
            ),
        ))
    }

    fn install_platform_tools(app_dir: &Path) -> Result<String, (&'static str, String)> {
        let tmp = TempDir::new("pt").map_err(|e| (codes::USB_WRITE, e))?;
        let rel = fetch_platform_tools_release(&tmp)?;
        let versioned = format!("{}{}", PLATFORM_TOOLS_ARCHIVE_BASE, rel.file_name);
        let (zip_data, verification) = match download_verified_platform_tools_zip(
            requirements::PLATFORM_TOOLS_DOWNLOAD_URL,
            "latest",
            &tmp,
            &rel,
        ) {
            Ok((data, note)) => (data, format!("{note} via fixed official latest link")),
            Err((first_code, first_msg)) => {
                match download_verified_platform_tools_zip(&versioned, "stable", &tmp, &rel) {
                    Ok((data, note)) => (
                        data,
                        format!(
                            "{note} via official versioned URL {} (fixed link attempt: {})",
                            rel.file_name, first_msg
                        ),
                    ),
                    Err((second_code, second_msg)) => {
                        let code = if first_code == codes::USB_INTEGRITY
                            || second_code == codes::USB_INTEGRITY
                        {
                            codes::USB_INTEGRITY
                        } else if second_code == codes::USB_NETWORK {
                            codes::USB_NETWORK
                        } else {
                            second_code
                        };
                        return Err((
                            code,
                            format!(
                                "Platform-Tools verification failed: fixed latest link: {first_msg}; official {} link: {second_msg}",
                                rel.file_name
                            ),
                        ));
                    }
                }
            }
        };

        let archive = ZipArchive::new(&zip_data).map_err(|e| {
            (
                codes::USB_STRUCTURE,
                format!("invalid Platform-Tools ZIP: {e}"),
            )
        })?;
        let selections = [
            ("platform-tools/adb.exe", "adb.exe"),
            ("platform-tools/AdbWinApi.dll", "AdbWinApi.dll"),
            ("platform-tools/AdbWinUsbApi.dll", "AdbWinUsbApi.dll"),
        ];
        for (entry_name, _) in &selections {
            if archive.entry(entry_name).is_none() {
                return Err((
                    codes::USB_STRUCTURE,
                    format!("required entry {entry_name} missing from Platform-Tools ZIP"),
                ));
            }
        }
        let extract_dir = tmp.path.join("extracted");
        let extracted = archive
            .extract_selected(&extract_dir, &selections)
            .map_err(|e| map_zip_read_error("Platform-Tools entry", e))?;

        let mut signature_ok = 0usize;
        let mut signer_shown = String::new();
        for item in &extracted {
            let (rc, signer, err) = verify_authenticode(&item.path, GOOGLE_SIGNER)
                .map_err(|e| (codes::USB_INTEGRITY, format!("signature check error: {e}")))?;
            match rc {
                0 => {
                    signature_ok += 1;
                    if signer_shown.is_empty() {
                        signer_shown = if signer.is_empty() {
                            "Google LLC".to_string()
                        } else {
                            signer
                        };
                    }
                }
                2 => {
                    return Err((
                        codes::USB_INTEGRITY,
                        format!(
                            "Authenticode signer mismatch for {}: {}{}",
                            item.entry_name,
                            signer,
                            if err.is_empty() {
                                String::new()
                            } else {
                                format!(" ({err})")
                            }
                        ),
                    ));
                }
                3 => {
                    return Err((
                        codes::USB_INTEGRITY,
                        format!(
                            "missing Authenticode signature for {} ({}); refusing unverified Platform-Tools file",
                            item.entry_name, err
                        ),
                    ));
                }
                other => {
                    return Err((
                        codes::USB_INTEGRITY,
                        format!(
                            "invalid Authenticode signature for {} (result {other}): {err}",
                            item.entry_name
                        ),
                    ));
                }
            }
        }
        if signature_ok != extracted.len() {
            return Err((
                codes::USB_INTEGRITY,
                "not all Platform-Tools files passed Authenticode verification".to_string(),
            ));
        }
        let signature_note = format!("Authenticode verified ({signer_shown})");

        // Stage all three files inside app_dir first, then replace old files
        // while keeping backups so any failure restores the prior good files.
        fs::create_dir_all(app_dir).map_err(|e| {
            (
                codes::USB_WRITE,
                format!("could not create app dir {}: {e}", app_dir.display()),
            )
        })?;
        let mut staged: Vec<(PathBuf, PathBuf, Vec<u8>)> = Vec::new();
        for item in &extracted {
            let out_name = item
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file");
            let bytes = fs::read(&item.path).map_err(|e| {
                (
                    codes::USB_EXTRACT,
                    format!("could not read extracted {out_name}: {e}"),
                )
            })?;
            let tmp_final = app_dir.join(format!(".{out_name}.sawt-tmp-{}", std::process::id()));
            if let Err(e) = fs::write(&tmp_final, &bytes) {
                for (tmp_path, _, _) in &staged {
                    let _ = fs::remove_file(tmp_path);
                }
                let _ = fs::remove_file(&tmp_final);
                return Err((
                    codes::USB_WRITE,
                    format!("could not write {out_name} into {}: {e}", app_dir.display()),
                ));
            }
            staged.push((tmp_final, app_dir.join(out_name), bytes));
        }

        let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut installed: Vec<PathBuf> = Vec::new();
        let mut failure: Option<(PathBuf, String)> = None;
        for (tmp_final, final_path, _) in &staged {
            let out_name = final_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file");
            let backup = app_dir.join(format!(".{out_name}.sawt-bak-{}", std::process::id()));
            if final_path.exists() {
                if let Err(e) = fs::rename(final_path, &backup) {
                    failure = Some((
                        final_path.clone(),
                        format!("could not back up existing {out_name}: {e}"),
                    ));
                    break;
                }
                backups.push((backup, final_path.clone()));
            }
            match fs::rename(tmp_final, final_path) {
                Ok(()) => installed.push(final_path.clone()),
                Err(e) => {
                    failure = Some((
                        final_path.clone(),
                        format!("could not install {out_name}: {e}"),
                    ));
                    break;
                }
            }
        }
        if let Some((_, msg)) = failure {
            for (tmp_final, _, _) in &staged {
                let _ = fs::remove_file(tmp_final);
            }
            for path in &installed {
                let _ = fs::remove_file(path);
            }
            for (backup, original) in backups {
                let _ = fs::rename(backup, original);
            }
            return Err((codes::USB_WRITE, msg));
        }
        for (backup, _) in backups {
            let _ = fs::remove_file(backup);
        }

        Ok(format!(
            "Platform-Tools installed to {}; {verification}; {signature_note}",
            app_dir.display()
        ))
    }

    fn install_vbcable() -> Result<String, (&'static str, String)> {
        let tmp = TempDir::new("vb")
            .map_err(|e| (codes::VBCABLE_FAILED, format!("temp dir failed: {e}")))?;
        let page_path = tmp.path.join("vb-cable.html");
        let (page_failed, page_note, parsed_pack) =
            match download(requirements::VBCABLE_PAGE_URL, &page_path) {
                Ok(()) => match fs::metadata(&page_path) {
                    Ok(meta) if meta.len() > MAX_HTML_BYTES => (
                        true,
                        format!("product page exceeded size limit ({} bytes)", meta.len()),
                        None,
                    ),
                    Ok(_) => match fs::read(&page_path) {
                        Ok(html) => match parse_best_vb_pack_name(&html) {
                            Some(found) => {
                                (false, format!("product page selected {found}"), Some(found))
                            }
                            None => (
                                true,
                                "product page did not list a valid VB-CABLE pack".to_string(),
                                None,
                            ),
                        },
                        Err(e) => (true, format!("product page unreadable: {e}"), None),
                    },
                    Err(e) => (true, format!("product page metadata failed: {e}"), None),
                },
                Err(e) => (true, format!("product page download failed: {e}"), None),
            };
        let pack_name = parsed_pack
            .filter(|name| is_valid_vb_pack_name(name))
            .unwrap_or_else(|| VBCABLE_FALLBACK_PACK.to_string());
        let zip_path = tmp.path.join("vb-cable.zip");
        let primary_url = vb_pack_download_url(&pack_name).ok_or_else(|| {
            (
                codes::VBCABLE_NETWORK,
                "invalid VB-CABLE download URL".to_string(),
            )
        })?;
        let mut used_pack = pack_name.clone();
        if let Err(primary_err) = download(&primary_url, &zip_path) {
            let fallback_url = vb_pack_download_url(VBCABLE_FALLBACK_PACK).unwrap_or_default();
            let _ = fs::remove_file(&zip_path);
            match download(&fallback_url, &zip_path) {
                Ok(()) => {
                    used_pack = VBCABLE_FALLBACK_PACK.to_string();
                }
                Err(fallback_err) => {
                    let code = if page_failed {
                        codes::VBCABLE_PAGE
                    } else {
                        codes::VBCABLE_NETWORK
                    };
                    return Err((
                        code,
                        format!(
                            "VB-CABLE download failed ({primary_err}); fallback {VBCABLE_FALLBACK_PACK} failed ({fallback_err}); {page_note}"
                        ),
                    ));
                }
            }
        }

        let len = fs::metadata(&zip_path)
            .map_err(|e| {
                (
                    codes::VBCABLE_STRUCTURE,
                    format!("could not stat VB-CABLE ZIP: {e}"),
                )
            })?
            .len();
        if !(MIN_VBCABLE_ZIP_BYTES..=MAX_VBCABLE_ZIP_BYTES).contains(&len) {
            return Err((
                codes::VBCABLE_STRUCTURE,
                format!(
                    "VB-CABLE ZIP size {len} is outside the expected range ({MIN_VBCABLE_ZIP_BYTES}..{MAX_VBCABLE_ZIP_BYTES})"
                ),
            ));
        }
        let zip_data = fs::read(&zip_path).map_err(|e| {
            (
                codes::VBCABLE_STRUCTURE,
                format!("could not read VB-CABLE ZIP: {e}"),
            )
        })?;
        let archive = ZipArchive::new(&zip_data).map_err(|e| {
            (
                codes::VBCABLE_STRUCTURE,
                format!("invalid VB-CABLE ZIP: {e}"),
            )
        })?;
        if archive.entry("VBCABLE_Setup_x64.exe").is_none() {
            return Err((
                codes::VBCABLE_STRUCTURE,
                "VBCABLE_Setup_x64.exe missing from VB-CABLE ZIP".to_string(),
            ));
        }
        let extract_dir = tmp.path.join("extracted");
        archive.extract_all_safe(&extract_dir).map_err(|e| {
            (
                codes::VBCABLE_STRUCTURE,
                format!("could not extract VB-CABLE ZIP safely: {e}"),
            )
        })?;
        let setup_exe = extract_dir.join("VBCABLE_Setup_x64.exe");
        if !setup_exe.is_file() {
            return Err((
                codes::VBCABLE_STRUCTURE,
                "VBCABLE_Setup_x64.exe was not extracted".to_string(),
            ));
        }
        let (rc, signer, err) = verify_authenticode(&setup_exe, VBCABLE_SIGNER).map_err(|e| {
            (
                codes::VBCABLE_SIGNATURE,
                format!("signature check error: {e}"),
            )
        })?;
        if rc != 0 {
            return Err((
                codes::VBCABLE_SIGNATURE,
                format!(
                    "VBCABLE_Setup_x64.exe signature check failed (result {rc}, signer '{signer}'): {err}"
                ),
            ));
        }
        let signer_shown = if signer.is_empty() {
            "BUREL VINCENT".to_string()
        } else {
            signer
        };
        match shell_execute_runas(&setup_exe, &extract_dir) {
            Ok(LaunchOutcome::Cancelled) => Err((
                codes::VBCABLE_UAC_CANCELLED,
                "Windows elevation request for VB-CABLE was cancelled".to_string(),
            )),
            Ok(LaunchOutcome::Exited(0)) => Ok(format!(
                "VB-CABLE installer ({used_pack}, {page_note}) verified signer {signer_shown} and finished; a Windows restart may be required"
            )),
            Ok(LaunchOutcome::Exited(code)) => Err((
                codes::VBCABLE_FAILED,
                format!("VB-CABLE installer exited with code {code}"),
            )),
            Err((stage, msg)) => {
                let code = if stage == "launch" {
                    codes::VBCABLE_LAUNCH
                } else {
                    codes::VBCABLE_FAILED
                };
                Err((code, format!("VB-CABLE installer failed: {msg}")))
            }
        }
    }

    pub fn cmd_check(args: &[String]) -> i32 {
        let app_dir = flag_value(args, &["--app-dir"])
            .map(PathBuf::from)
            .unwrap_or_else(default_app_dir);
        let result_file = flag_value(args, &["--result-file"]);
        let pt = requirements::setup_probe_platform_tools(&app_dir);
        let vb = requirements::setup_probe_vbcable("");
        let usb = if pt.present { "present" } else { "missing" };
        let vbcable = if vb.present { "present" } else { "missing" };
        let state = match vb.state.as_str() {
            "active" | "inactive" | "driver" | "missing" => vb.state.as_str(),
            _ => "missing",
        };
        let adb_path = if pt.present { pt.path.as_str() } else { "" };
        let app_dir_text = app_dir.to_string_lossy().into_owned();
        let lines: Vec<(&str, String)> = vec![
            ("app_dir", app_dir_text),
            ("usb", usb.to_string()),
            ("vbcable", vbcable.to_string()),
            ("vbcable_state", state.to_string()),
            ("adb_path", adb_path.to_string()),
        ];
        match emit_lines(&lines, result_file.as_deref()) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("setup check: could not write result file: {e}");
                1
            }
        }
    }

    pub fn cmd_apply(args: &[String]) -> i32 {
        let app_dir = match flag_value(args, &["--app-dir"]) {
            Some(v) => PathBuf::from(v),
            None => {
                eprintln!("usage: sawt setup apply --app-dir DIR --usb 0|1 --vbcable 0|1 [--result-file PATH]");
                return 2;
            }
        };
        let usb_req = match flag_value(args, &["--usb"]).as_deref() {
            Some("1") => true,
            Some("0") => false,
            _ => {
                eprintln!("setup apply requires --usb 0 or 1");
                return 2;
            }
        };
        let vb_req = match flag_value(args, &["--vbcable"]).as_deref() {
            Some("1") => true,
            Some("0") => false,
            _ => {
                eprintln!("setup apply requires --vbcable 0 or 1");
                return 2;
            }
        };
        let result_file = flag_value(args, &["--result-file"]);
        let app_dir_text = app_dir.to_string_lossy().into_owned();
        let mut lines: Vec<(&str, String)> = vec![("app_dir", app_dir_text)];
        let mut failures = false;

        if usb_req {
            let pt = requirements::setup_probe_platform_tools(&app_dir);
            if pt.present {
                let detail = if pt.path.is_empty() {
                    "already present".to_string()
                } else {
                    format!("already present at {} ({})", pt.path, pt.method)
                };
                lines.push(("usb", "ok".to_string()));
                lines.push(("usb_error", String::new()));
                lines.push(("usb_detail", detail));
            } else {
                match install_platform_tools(&app_dir) {
                    Ok(detail) => {
                        lines.push(("usb", "ok".to_string()));
                        lines.push(("usb_error", String::new()));
                        lines.push(("usb_detail", detail));
                    }
                    Err((code, detail)) => {
                        failures = true;
                        lines.push(("usb", "failed".to_string()));
                        lines.push(("usb_error", code.to_string()));
                        lines.push(("usb_detail", detail));
                    }
                }
            }
        } else {
            lines.push(("usb", "not_requested".to_string()));
            lines.push(("usb_error", String::new()));
            lines.push(("usb_detail", String::new()));
        }

        if vb_req {
            let vb = requirements::setup_probe_vbcable("");
            if vb.present {
                let detail = format!("already present (state {})", vb.state);
                lines.push(("vbcable", "ok".to_string()));
                lines.push(("vbcable_error", String::new()));
                lines.push(("vbcable_detail", detail));
            } else {
                match install_vbcable() {
                    Ok(detail) => {
                        lines.push(("vbcable", "ok".to_string()));
                        lines.push(("vbcable_error", String::new()));
                        lines.push(("vbcable_detail", detail));
                    }
                    Err((code, detail)) => {
                        failures = true;
                        lines.push(("vbcable", "failed".to_string()));
                        lines.push(("vbcable_error", code.to_string()));
                        lines.push(("vbcable_detail", detail));
                    }
                }
            }
        } else {
            lines.push(("vbcable", "not_requested".to_string()));
            lines.push(("vbcable_error", String::new()));
            lines.push(("vbcable_detail", String::new()));
        }

        if let Err(e) = emit_lines(&lines, result_file.as_deref()) {
            eprintln!("setup apply: could not write result file: {e}");
            return 1;
        }
        if failures {
            1
        } else {
            0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(tag: &str) -> PathBuf {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("sawt-setup-test-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn push_u16(out: &mut Vec<u8>, v: u16) {
        out.extend_from_slice(&v.to_le_bytes());
    }

    fn push_u32(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_le_bytes());
    }

    // name, uncompressed, method, compressed bytes
    fn build_zip(entries: &[(&str, &[u8], u16, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, raw, method, comp) in entries {
            let local_off = out.len() as u32;
            let crc = crc32(raw);
            out.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
            push_u16(&mut out, 20);
            push_u16(&mut out, 0);
            push_u16(&mut out, *method);
            push_u16(&mut out, 0);
            push_u16(&mut out, 0);
            push_u32(&mut out, crc);
            push_u32(&mut out, comp.len() as u32);
            push_u32(&mut out, raw.len() as u32);
            push_u16(&mut out, name.len() as u16);
            push_u16(&mut out, 0);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(comp);

            central.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
            push_u16(&mut central, 20);
            push_u16(&mut central, 20);
            push_u16(&mut central, 0);
            push_u16(&mut central, *method);
            push_u16(&mut central, 0);
            push_u16(&mut central, 0);
            push_u32(&mut central, crc);
            push_u32(&mut central, comp.len() as u32);
            push_u32(&mut central, raw.len() as u32);
            push_u16(&mut central, name.len() as u16);
            push_u16(&mut central, 0);
            push_u16(&mut central, 0);
            push_u16(&mut central, 0);
            push_u16(&mut central, 0);
            push_u32(&mut central, 0);
            push_u32(&mut central, local_off);
            central.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
        push_u16(&mut out, 0);
        push_u16(&mut out, 0);
        push_u16(&mut out, entries.len() as u16);
        push_u16(&mut out, entries.len() as u16);
        push_u32(&mut out, cd_size);
        push_u32(&mut out, cd_offset);
        push_u16(&mut out, 0);
        out
    }

    const DEFLATE_FIXED_HELLO: &[u8] =
        &[0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x01];
    const DEFLATE_DYNAMIC: &[u8] = &[
        0x2b, 0xc9, 0x48, 0x55, 0x28, 0x2c, 0xcd, 0x4c, 0xce, 0x56, 0x48, 0x2a, 0xca, 0x2f, 0xcf,
        0x53, 0x48, 0xcb, 0xaf, 0x50, 0xc8, 0x2a, 0xcd, 0x2d, 0x28, 0x56, 0xc8, 0x2f, 0x4b, 0x2d,
        0x52, 0x28, 0x01, 0x4a, 0xe7, 0x24, 0x56, 0x55, 0x2a, 0xa4, 0xe4, 0xa7, 0xeb, 0x81, 0x79,
        0xa3, 0x8a, 0x47, 0x15, 0x8f, 0x2a, 0x1e, 0x55, 0x3c, 0xaa, 0x78, 0x54, 0xf1, 0x30, 0x52,
        0x6c, 0x60, 0x68, 0x64, 0x6c, 0x62, 0x6a, 0x66, 0x6e, 0x61, 0x39, 0xca, 0x22, 0xc4, 0x02,
        0x00,
    ];
    const DEFLATE_STORED: &[u8] = &[
        0x01, 0x11, 0x00, 0xee, 0xff, b's', b't', b'o', b'r', b'e', b'd', b'-', b'b', b'l', b'o',
        b'c', b'k', b'-', b'd', b'a', b't', b'a',
    ];

    #[test]
    fn crypto_sha1_vectors() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    #[test]
    fn crc32_vectors() {
        assert_eq!(crc32(b""), 0);
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"hello hello hello hello"), 0x8D3D_51E3);
    }

    #[test]
    fn inflate_stored_fixed_and_dynamic_blocks() {
        assert_eq!(
            inflate_raw(DEFLATE_STORED, 1024).unwrap(),
            b"stored-block-data"
        );
        assert_eq!(
            inflate_raw(DEFLATE_FIXED_HELLO, 1024).unwrap(),
            b"hello hello hello hello"
        );
        let expected = b"the quick brown fox jumps over the lazy dog. "
            .iter()
            .copied()
            .cycle()
            .take(45 * 40)
            .chain(b"0123456789".iter().copied().cycle().take(300))
            .collect::<Vec<u8>>();
        assert_eq!(inflate_raw(DEFLATE_DYNAMIC, 1 << 20).unwrap(), expected);
        assert!(inflate_raw(DEFLATE_FIXED_HELLO, 4).is_err());
        assert!(inflate_raw(&[0x07], 100).is_err());
    }

    #[test]
    fn zip_parse_extract_selected_and_all_safe() {
        let zip = build_zip(&[
            ("platform-tools/", b"", 0, b""),
            (
                "platform-tools/adb.exe",
                b"hello hello hello hello",
                8,
                DEFLATE_FIXED_HELLO,
            ),
            (
                "platform-tools/AdbWinApi.dll",
                b"dll-bytes",
                0,
                b"dll-bytes",
            ),
            (
                "platform-tools/AdbWinUsbApi.dll",
                b"usb-bytes",
                0,
                b"usb-bytes",
            ),
        ]);
        let archive = ZipArchive::new(&zip).unwrap();
        assert_eq!(archive.entries().len(), 4);
        let dir = temp_dir("selected");
        let extracted = archive
            .extract_selected(
                &dir,
                &[
                    ("platform-tools/adb.exe", "adb.exe"),
                    ("platform-tools/AdbWinApi.dll", "AdbWinApi.dll"),
                ],
            )
            .unwrap();
        assert_eq!(extracted.len(), 2);
        assert_eq!(
            fs::read(dir.join("adb.exe")).unwrap(),
            b"hello hello hello hello"
        );
        assert_eq!(fs::read(dir.join("AdbWinApi.dll")).unwrap(), b"dll-bytes");
        assert!(archive
            .extract_selected(&dir, &[("platform-tools/missing", "x")])
            .is_err());
        assert!(archive
            .extract_selected(&dir, &[("platform-tools/adb.exe", "../x")])
            .is_err());

        let all_dir = temp_dir("all");
        let all = archive.extract_all_safe(&all_dir).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(
            fs::read(all_dir.join("platform-tools/AdbWinUsbApi.dll")).unwrap(),
            b"usb-bytes"
        );
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(all_dir);
    }

    #[test]
    fn zip_rejects_traversal_crc_mismatch_and_unsupported_methods() {
        for bad_name in [
            "../evil.txt",
            "/absolute.txt",
            "a/../../b.txt",
            "a\\b.txt",
            "C:/evil.txt",
            "a//b.txt",
            ".",
        ] {
            let zip = build_zip(&[(bad_name, b"x", 0, b"x")]);
            assert!(
                matches!(ZipArchive::new(&zip), Err(ZipError::UnsafeName(_))),
                "name {bad_name:?} should be rejected"
            );
        }
        // Corrupt CRC in the central and local headers of a stored entry.
        let mut zip = build_zip(&[("file.txt", b"data", 0, b"data")]);
        let bad_crc = crc32(b"data") ^ 0xFFFF_FFFF;
        zip[14..18].copy_from_slice(&bad_crc.to_le_bytes());
        let cd_off = u32::from_le_bytes([
            zip[zip.len() - 6],
            zip[zip.len() - 5],
            zip[zip.len() - 4],
            zip[zip.len() - 3],
        ]) as usize;
        zip[cd_off + 16..cd_off + 20].copy_from_slice(&bad_crc.to_le_bytes());
        let archive = ZipArchive::new(&zip).unwrap();
        let entry = archive.entry("file.txt").unwrap();
        assert!(matches!(
            archive.read_entry_data(entry),
            Err(ZipError::CrcMismatch(_))
        ));

        let zip = build_zip(&[("file.txt", b"data", 12, b"data")]);
        assert!(matches!(
            ZipArchive::new(&zip),
            Err(ZipError::Unsupported(_))
        ));
    }

    #[test]
    fn official_urls_and_vb_page_parsing() {
        assert!(is_allowed_official_url(
            requirements::PLATFORM_TOOLS_DOWNLOAD_URL
        ));
        assert!(is_allowed_official_url(
            requirements::PLATFORM_TOOLS_PAGE_URL
        ));
        assert!(is_allowed_official_url(requirements::ANDROID_SDK_TERMS_URL));
        assert!(is_allowed_official_url(requirements::VBCABLE_PAGE_URL));
        assert!(is_allowed_official_url(requirements::VBCABLE_DONATION_URL));
        assert!(is_allowed_official_url(ANDROID_REPO_XML_URL));
        assert!(is_allowed_official_url(
            "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip"
        ));
        for bad in [
            "http://dl.google.com/android/repository/platform-tools-latest-windows.zip",
            "https://evil.example/dl.google.com/x.zip",
            "https://dl.google.com.evil.example/x.zip",
            "https://user@dl.google.com/x.zip",
            "https://dl.google.com:443/x.zip",
            "https://dl.google.com/../x.zip",
        ] {
            assert!(!is_allowed_official_url(bad), "should reject {bad}");
        }
        assert!(is_valid_vb_pack_name("VBCABLE_Driver_Pack46.zip"));
        assert!(!is_valid_vb_pack_name("VBCABLE_Driver_Pack.zip"));
        assert!(!is_valid_vb_pack_name("VBCABLE_Driver_Pack46.zip.exe"));
        assert!(!is_valid_vb_pack_name("../VBCABLE_Driver_Pack46.zip"));
        assert_eq!(
            vb_pack_download_url("VBCABLE_Driver_Pack46.zip").unwrap(),
            "https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip"
        );
        assert!(vb_pack_download_url("../evil.zip").is_none());

        let page = br#"<a href="download/VBCABLE_Driver_Pack43.zip">old</a>
            <a href="https://download.vb-audio.com/Download_CABLE/VBCABLE_Driver_Pack46.zip">new</a>
            VBCABLE_Driver_Pack46.zip"#;
        assert_eq!(
            parse_best_vb_pack_name(page).as_deref(),
            Some("VBCABLE_Driver_Pack46.zip")
        );
        let page2 = b"VBCABLE_Driver_Pack12.zip VBCABLE_Driver_Pack7.zip";
        assert_eq!(
            parse_best_vb_pack_name(page2).as_deref(),
            Some("VBCABLE_Driver_Pack12.zip")
        );
        assert!(parse_best_vb_pack_name(b"nothing here").is_none());
    }

    #[test]
    fn repository_xml_parsing_selects_highest_stable_windows() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<repository>
  <channel id="channel-0">stable</channel>
  <channel id="channel-1">beta</channel>
  <channel id="channel-2">dev</channel>
  <channel id="channel-3">canary</channel>
  <remotePackage path="platform-tools">
    <revision><major>37</major><minor>0</minor><micro>4</micro></revision>
    <channelRef ref="channel-2"/>
    <archives>
      <archive>
        <complete>
          <size>8186951</size>
          <checksum type="sha1">1f41bf0a29e264e62226a9800c7e5b7c0f2b39e8</checksum>
          <url>platform-tools_r37.0.4-win.zip</url>
        </complete>
        <host-os>windows</host-os>
      </archive>
    </archives>
  </remotePackage>
  <remotePackage path="platform-tools">
    <revision><major>37</major><minor>0</minor><micro>1</micro></revision>
    <channelRef ref="channel-0"/>
    <archives>
      <archive>
        <complete>
          <size>8000000</size>
          <checksum type="sha1">1111111111111111111111111111111111111111</checksum>
          <url>platform-tools_r37.0.1-win.zip</url>
        </complete>
        <host-os>windows</host-os>
      </archive>
    </archives>
  </remotePackage>
  <remotePackage path="platform-tools">
    <revision><major>37</major><minor>0</minor><micro>3</micro></revision>
    <channelRef ref="channel-0"/>
    <archives>
      <archive>
        <complete>
          <size>9571024</size>
          <checksum type="sha1">e1579b288a7ae4e9bc28dedec6a154d78b3c04ed</checksum>
          <url>platform-tools_r37.0.3-linux.zip</url>
        </complete>
        <host-os>linux</host-os>
      </archive>
      <archive>
        <complete>
          <size>8188601</size>
          <checksum type="sha1">7fea85bc18d0480bc81d3603952d666f49496e5a</checksum>
          <url>platform-tools_r37.0.3-win.zip</url>
        </complete>
        <host-os>windows</host-os>
      </archive>
    </archives>
  </remotePackage>
  <remotePackage path="build-tools;35.0.0">
    <revision><major>99</major><minor>0</minor><micro>0</micro></revision>
    <channelRef ref="channel-0"/>
  </remotePackage>
</repository>"#;
        let rel = select_platform_tools_stable(xml).unwrap();
        assert_eq!(rel.version, "37.0.3");
        assert_eq!(rel.size, 8188601);
        assert_eq!(rel.sha1, "7fea85bc18d0480bc81d3603952d666f49496e5a");
        assert_eq!(rel.file_name, "platform-tools_r37.0.3-win.zip");
        assert!(select_platform_tools_stable("<repository></repository>").is_err());
    }

    #[test]
    fn result_lines_are_single_line_key_values() {
        let text = format_result_lines(&[
            ("usb", "failed".to_string()),
            ("usb_detail", "line1\nline2\rline3".to_string()),
        ]);
        assert_eq!(text, "usb=failed\nusb_detail=line1 line2 line3\n");
    }

    #[test]
    fn real_zip_fixture_when_provided() {
        let Some(path) = std::env::var_os("SAWT_REAL_ZIP_FIXTURE") else {
            return;
        };
        let data = fs::read(path).unwrap();
        let archive = ZipArchive::new(&data).unwrap();
        let dir = temp_dir("real");
        let extracted = archive.extract_all_safe(&dir).unwrap();
        println!(
            "real fixture: {} entries, {} files extracted",
            archive.entries().len(),
            extracted.len()
        );
        for item in archive.entries() {
            if !item.name.ends_with('/') {
                let bytes = fs::read(dir.join(&item.name)).unwrap();
                println!(
                    "{} size={} crc={:08x} sha256={}",
                    item.name,
                    bytes.len(),
                    item.crc32,
                    crypto::hex_lower(&crypto::sha256(&bytes))
                );
            }
        }
        let _ = fs::remove_dir_all(dir);
    }
}
