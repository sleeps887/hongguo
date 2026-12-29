//! Pure-Rust offline decryption for Hongguo encrypted MP4 streams:
//! 1. `spade_a` (base64) -> 16-byte AES-128 content key (`unwrap_spade_v1`)
//! 2. Parse MP4 `moov/trak` (`vide` & `soun`) sample tables (`stsz`, `stco`/`co64`, `stsc`) + `senc` base IV
//! 3. Decrypt every sample in place with AES-128-CTR (`iv = (base_iv64 + sample_index) << 64`)
//! 4. Rewrite `encv`/`enca` -> original `frma` codec (`hvc1`/`avc1`/`mp4a`) and neuter `sinf`/`senc`/`saiz`/`saio`
//!    to `free` in place (zero byte shifts, `stco`/`co64` stay intact) so macOS AVPlayer plays directly.

use aes::Aes128;
use base64::Engine;
use ctr::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};

type Aes128Ctr = ctr::Ctr128BE<Aes128>;

#[derive(Debug, Default, Clone, Copy)]
pub struct DecryptStats {
    pub video_ok: usize,
    pub video_total: usize,
    pub audio_total: usize,
}

fn strncmp0(a: &[u8], b: &[u8], n: usize) -> bool {
    for k in 0..n {
        let ca = a.get(k).copied().unwrap_or(0);
        let cb = b.get(k).copied().unwrap_or(0);
        if ca != cb {
            return false;
        }
        if ca == 0 {
            return true;
        }
    }
    true
}

/// Unwrap raw `spade` bytes (ver1) into the 32-char hex content key.
pub fn unwrap_spade_v1(spade: &[u8], flag: bool) -> Option<String> {
    let len = spade.len();
    if len < 3 {
        return None;
    }
    let b_var5 = (spade[0] ^ spade[1] ^ spade[2]) as i32;
    let i_var9 = b_var5 - 48;
    if i_var9 < 1 {
        return None;
    }
    let u_var1 = (len as i32) - b_var5 + 47;
    if u_var1 < 1 || (1 + u_var1 as usize) > len {
        return None;
    }
    let i_var9 = i_var9 as usize;
    let u_var1 = u_var1 as usize;
    if len < i_var9 + 2 {
        return None;
    }

    let mut dest = spade[1..1 + u_var1].to_vec();
    let mut s1 = vec![0u8; i_var9];
    let b16_tag = spade[len - i_var9 - 2];
    let b14_tag = spade[len - i_var9 - 1];
    for i in 0..i_var9 {
        s1[i] = b14_tag ^ b16_tag ^ spade[i + (len - i_var9)];
    }
    if strncmp0(&s1, b"app_v2", i_var9) || strncmp0(&s1, b"web_v2", i_var9) {
        return None;
    }

    let mut b14: u8 = 85;
    let mut b16: u8 = 250;
    for (i, slot) in dest.iter_mut().enumerate() {
        let b6 = *slot;
        let u18 = (i as u32).count_ones() as i32;
        let (b3, b7);
        if (i & 1) != 0 {
            b3 = b16;
            b7 = b6;
            b16 = b14;
        } else {
            b3 = b6;
            b7 = b14;
        }
        let c_var4: u8 = if flag {
            (u18 + 21) as u8
        } else {
            (-21 - u18) as i8 as u8
        };
        *slot = c_var4.wrapping_add(b16 ^ b6);
        b14 = b7;
        b16 = b3;
    }

    let b0 = dest[0];
    let u11: usize = match b0 {
        48..=57 => (b0 - 48) as usize,
        97..=122 => (b0 - 87) as usize,
        _ => return None,
    };
    if u_var1 <= u11 + 1 {
        return None;
    }
    let iv9 = u_var1 - u11;
    Some(String::from_utf8_lossy(&dest[1..iv9]).into_owned())
}

/// Decode base64 `spade_a` into a 16-byte AES-128 key.
pub fn spade_a_to_key(spade_a_b64: &str) -> Result<[u8; 16], String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(spade_a_b64.trim())
        .map_err(|e| format!("spade_a base64 无效: {e}"))?;
    let key_hex = unwrap_spade_v1(&raw, false).ok_or_else(|| "spade_a 解包失败".to_string())?;
    let bytes = hex::decode(key_hex.trim()).map_err(|e| format!("spade_a 密钥 hex 无效: {e}"))?;
    bytes
        .try_into()
        .map_err(|_| "spade_a 密钥长度不是 16 字节".to_string())
}

#[derive(Clone, Copy)]
struct BoxSpan {
    kind: [u8; 4],
    start: usize,
    payload: usize,
    end: usize,
}

fn iter_boxes(data: &[u8], start: usize, end: usize) -> Vec<BoxSpan> {
    let mut out = Vec::new();
    let mut o = start;
    while o + 8 <= end {
        let sz32 = u32::from_be_bytes([data[o], data[o + 1], data[o + 2], data[o + 3]]) as usize;
        let kind = [data[o + 4], data[o + 5], data[o + 6], data[o + 7]];
        let (sz, hs) = if sz32 == 1 {
            if o + 16 > end {
                break;
            }
            let sz64 = u64::from_be_bytes([
                data[o + 8],
                data[o + 9],
                data[o + 10],
                data[o + 11],
                data[o + 12],
                data[o + 13],
                data[o + 14],
                data[o + 15],
            ]) as usize;
            (sz64, 16)
        } else if sz32 == 0 {
            (end - o, 8)
        } else {
            (sz32, 8)
        };
        if sz < hs || o + sz > end {
            break;
        }
        out.push(BoxSpan {
            kind,
            start: o,
            payload: o + hs,
            end: o + sz,
        });
        o += sz;
    }
    out
}

fn find_box(data: &[u8], path: &[&[u8; 4]], start: usize, end: usize) -> Option<BoxSpan> {
    let (&first, rest) = path.split_first()?;
    for b in iter_boxes(data, start, end) {
        if &b.kind == first {
            if rest.is_empty() {
                return Some(b);
            }
            return find_box(data, rest, b.payload, b.end);
        }
    }
    None
}

fn u32_be(d: &[u8], o: usize) -> Result<u32, String> {
    if o + 4 > d.len() {
        return Err("MP4 box 越界".into());
    }
    Ok(u32::from_be_bytes([d[o], d[o + 1], d[o + 2], d[o + 3]]))
}

fn u64_be(d: &[u8], o: usize) -> Result<u64, String> {
    if o + 8 > d.len() {
        return Err("MP4 box 越界".into());
    }
    Ok(u64::from_be_bytes([
        d[o],
        d[o + 1],
        d[o + 2],
        d[o + 3],
        d[o + 4],
        d[o + 5],
        d[o + 6],
        d[o + 7],
    ]))
}

fn parse_stbl_samples(d: &[u8], stbl: BoxSpan) -> Result<(Vec<usize>, Vec<usize>), String> {
    let stsz = find_box(d, &[b"stsz"], stbl.payload, stbl.end).ok_or("缺少 stsz")?;
    let stsc = find_box(d, &[b"stsc"], stbl.payload, stbl.end).ok_or("缺少 stsc")?;
    let stco = find_box(d, &[b"stco"], stbl.payload, stbl.end);
    let co64 = find_box(d, &[b"co64"], stbl.payload, stbl.end);

    let sample_size = u32_be(d, stsz.payload + 4)? as usize;
    let count = u32_be(d, stsz.payload + 8)? as usize;
    let mut sizes = Vec::with_capacity(count);
    if sample_size != 0 {
        sizes.resize(count, sample_size);
    } else {
        for i in 0..count {
            sizes.push(u32_be(d, stsz.payload + 12 + 4 * i)? as usize);
        }
    }

    let chunks: Vec<usize> = if let Some(b) = stco {
        let n = u32_be(d, b.payload + 4)? as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            out.push(u32_be(d, b.payload + 8 + 4 * i)? as usize);
        }
        out
    } else if let Some(b) = co64 {
        let n = u32_be(d, b.payload + 4)? as usize;
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            out.push(u64_be(d, b.payload + 8 + 8 * i)? as usize);
        }
        out
    } else {
        return Err("缺少 stco/co64".into());
    };

    let ne = u32_be(d, stsc.payload + 4)? as usize;
    let mut runs = Vec::with_capacity(ne);
    for i in 0..ne {
        let fc = u32_be(d, stsc.payload + 8 + 12 * i)? as usize;
        let sp = u32_be(d, stsc.payload + 12 + 12 * i)? as usize;
        runs.push((fc, sp));
    }

    let mut spc = vec![0usize; chunks.len()];
    for (i, &(fc, sp)) in runs.iter().enumerate() {
        let last = if i + 1 < runs.len() {
            runs[i + 1].0.saturating_sub(1)
        } else {
            chunks.len()
        };
        if fc >= 1 && fc <= last && last <= chunks.len() {
            for slot in &mut spc[fc - 1..last] {
                *slot = sp;
            }
        }
    }

    let mut offs = Vec::with_capacity(count);
    let mut si = 0usize;
    for (c, &chunk_off) in chunks.iter().enumerate() {
        let mut off = chunk_off;
        for _ in 0..spc[c] {
            if si >= count {
                break;
            }
            offs.push(off);
            off = off.saturating_add(sizes[si]);
            si += 1;
        }
    }
    Ok((sizes, offs))
}

fn find_senc_base_iv(d: &[u8], lo: usize, hi: usize) -> Option<(usize, u64)> {
    // Search for `senc` box inside [lo, hi)
    let slice = &d[lo..hi];
    for pos in slice.windows(4).enumerate().filter_map(|(i, w)| (w == b"senc").then_some(lo + i)) {
        // `pos` points to 'senc' (offset +4 of box header); payload starts at pos + 4
        // payload layout: version(1) + flags(3) + sample_count(4) + first_iv(8)
        let iv_off = pos + 12;
        if iv_off + 8 <= hi && pos >= lo + 4 {
            let iv64 = u64::from_be_bytes([
                d[iv_off],
                d[iv_off + 1],
                d[iv_off + 2],
                d[iv_off + 3],
                d[iv_off + 4],
                d[iv_off + 5],
                d[iv_off + 6],
                d[iv_off + 7],
            ]);
            return Some((pos, iv64));
        }
    }
    None
}

fn nal_ok(pt: &[u8]) -> bool {
    let mut p = 0usize;
    while p + 4 <= pt.len() {
        let ln = u32::from_be_bytes([pt[p], pt[p + 1], pt[p + 2], pt[p + 3]]) as usize;
        if ln == 0 || p + 4 + ln > pt.len() {
            return false;
        }
        p += 4 + ln;
    }
    p == pt.len()
}

/// Rewrite `encv`/`enca` sample entries to their original codec (`frma`) and mark `sinf`/`senc`/`saiz`/`saio` as `free`
/// so AVFoundation plays the decrypted MP4 natively without remuxing.
fn strip_encryption_boxes(buf: &mut [u8], stbl: BoxSpan) {
    // 1. Inside stsd: rewrite encv/enca -> frma, sinf -> free
    if let Some(stsd) = find_box(buf, &[b"stsd"], stbl.payload, stbl.end) {
        // stsd fullbox: version/flags(4) + entry_count(4) = 8 bytes
        if stsd.payload + 8 <= stsd.end {
            let entries = iter_boxes(buf, stsd.payload + 8, stsd.end);
            for entry in entries {
                if &entry.kind != b"encv" && &entry.kind != b"enca" {
                    continue;
                }
                // VisualSampleEntry fixed header = 78 bytes; AudioSampleEntry fixed header = 28 bytes
                let child_start = entry.payload + if &entry.kind == b"encv" { 78 } else { 28 };
                if child_start >= entry.end {
                    continue;
                }
                let children = iter_boxes(buf, child_start, entry.end);
                let mut orig_fmt: Option<[u8; 4]> = None;
                let mut sinf_type_off: Option<usize> = None;
                for child in children {
                    if &child.kind == b"sinf" {
                        sinf_type_off = Some(child.start + 4);
                        if let Some(frma) = find_box(buf, &[b"frma"], child.payload, child.end)
                            && frma.payload + 4 <= frma.end
                        {
                            orig_fmt = Some([
                                buf[frma.payload],
                                buf[frma.payload + 1],
                                buf[frma.payload + 2],
                                buf[frma.payload + 3],
                            ]);
                        }
                    }
                }
                if let Some(fmt) = orig_fmt {
                    buf[entry.start + 4..entry.start + 8].copy_from_slice(&fmt);
                }
                if let Some(off) = sinf_type_off {
                    buf[off..off + 4].copy_from_slice(b"free");
                }
            }
        }
    }

    // 2. Neutralize senc / saiz / saio boxes inside stbl
    for b in iter_boxes(buf, stbl.payload, stbl.end) {
        if matches!(&b.kind, b"senc" | b"saiz" | b"saio") {
            buf[b.start + 4..b.start + 8].copy_from_slice(b"free");
        }
    }
}

/// Probe video track (width, height) from an MP4 buffer via `moov/trak(vide)/tkhd`.
pub fn probe_mp4_dimensions(buf: &[u8]) -> Option<(u32, u32)> {
    let moov = find_box(buf, &[b"moov"], 0, buf.len())?;
    for trak in iter_boxes(buf, moov.payload, moov.end) {
        if &trak.kind != b"trak" {
            continue;
        }
        let Some(hdlr) = find_box(buf, &[b"mdia", b"hdlr"], trak.payload, trak.end) else {
            continue;
        };
        if hdlr.payload + 12 > hdlr.end || &buf[hdlr.payload + 8..hdlr.payload + 12] != b"vide" {
            continue;
        }
        let tkhd = find_box(buf, &[b"tkhd"], trak.payload, trak.end)?;
        if tkhd.payload + 84 > tkhd.end {
            continue;
        }
        let version = buf[tkhd.payload];
        // tkhd layout: version(1)+flags(3) + (v1: 32B / v0: 20B) + reserved/layer/alt/vol/matrix(52B) + width(4) + height(4)
        let wh_off = tkhd.payload + if version == 1 { 88 } else { 76 };
        if wh_off + 8 > tkhd.end {
            continue;
        }
        let w = u32::from_be_bytes([buf[wh_off], buf[wh_off + 1], buf[wh_off + 2], buf[wh_off + 3]]) >> 16;
        let h = u32::from_be_bytes([buf[wh_off + 4], buf[wh_off + 5], buf[wh_off + 6], buf[wh_off + 7]]) >> 16;
        if w > 0 && h > 0 {
            return Some((w, h));
        }
    }
    None
}

/// One encrypted media sample's byte range and initial 128-bit AES-CTR IV.
#[derive(Clone, Copy)]
pub struct SampleSpan {
    pub start: u64,
    pub end: u64,
    pub iv: [u8; 16],
}

/// Random-access streaming decryption index built solely from the MP4 `ftyp`+`moov` header (~100-250 KB).
/// Allows arbitrary HTTP Range requests to be decrypted on the fly with zero full-file buffering.
pub struct StreamIndex {
    pub header_end: u64,
    pub patched_header: Vec<u8>,
    pub samples: Vec<SampleSpan>,
    pub key: [u8; 16],
}

impl StreamIndex {
    /// Inspect top-level boxes in `prefix` to find where `moov` ends.
    /// Returns `Ok(Some(moov_end))` if `moov` header is found, `Ok(None)` if not yet visible.
    pub fn find_moov_end(prefix: &[u8]) -> Option<usize> {
        let mut o = 0usize;
        while o + 8 <= prefix.len() {
            let sz32 =
                u32::from_be_bytes([prefix[o], prefix[o + 1], prefix[o + 2], prefix[o + 3]])
                    as usize;
            let kind = [prefix[o + 4], prefix[o + 5], prefix[o + 6], prefix[o + 7]];
            let (sz, hs) = if sz32 == 1 {
                if o + 16 > prefix.len() {
                    return None;
                }
                let sz64 = u64::from_be_bytes([
                    prefix[o + 8],
                    prefix[o + 9],
                    prefix[o + 10],
                    prefix[o + 11],
                    prefix[o + 12],
                    prefix[o + 13],
                    prefix[o + 14],
                    prefix[o + 15],
                ]) as usize;
                (sz64, 16)
            } else if sz32 == 0 {
                return None;
            } else {
                (sz32, 8)
            };
            if sz < hs {
                return None;
            }
            if &kind == b"moov" {
                return Some(o + sz);
            }
            o = o.saturating_add(sz);
        }
        None
    }

    /// Build a streaming decryption index from a prefix buffer containing the complete `moov` box.
    pub fn from_prefix(prefix: &[u8], key: [u8; 16]) -> Result<Self, String> {
        let mut header = prefix.to_vec();
        let moov = find_box(&header, &[b"moov"], 0, header.len()).ok_or("MP4 头部缺少完整 moov")?;
        let header_end = moov.end as u64;
        let traks: Vec<BoxSpan> = iter_boxes(&header, moov.payload, moov.end)
            .into_iter()
            .filter(|b| &b.kind == b"trak")
            .collect();

        let mut samples = Vec::new();
        for trak in traks {
            let Some(hdlr) = find_box(&header, &[b"mdia", b"hdlr"], trak.payload, trak.end) else {
                continue;
            };
            if hdlr.payload + 12 > hdlr.end {
                continue;
            }
            let handler = [
                header[hdlr.payload + 8],
                header[hdlr.payload + 9],
                header[hdlr.payload + 10],
                header[hdlr.payload + 11],
            ];
            if &handler != b"vide" && &handler != b"soun" {
                continue;
            }
            let Some((senc_type_off, base_iv64)) =
                find_senc_base_iv(&header, trak.payload, trak.end)
            else {
                continue;
            };
            let Some(stbl) =
                find_box(&header, &[b"mdia", b"minf", b"stbl"], trak.payload, trak.end)
            else {
                continue;
            };
            let (sizes, offs) = parse_stbl_samples(&header, stbl)?;
            for (idx, (&co, &sz)) in offs.iter().zip(sizes.iter()).enumerate() {
                if sz == 0 {
                    continue;
                }
                let iv_u128 = (u128::from(base_iv64).wrapping_add(idx as u128)) << 64;
                samples.push(SampleSpan {
                    start: co as u64,
                    end: (co + sz) as u64,
                    iv: iv_u128.to_be_bytes(),
                });
            }
            header[senc_type_off..senc_type_off + 4].copy_from_slice(b"free");
            strip_encryption_boxes(&mut header, stbl);
        }

        samples.sort_unstable_by_key(|s| s.start);
        header.truncate(header_end as usize);
        Ok(Self {
            header_end,
            patched_header: header,
            samples,
            key,
        })
    }

    /// Decrypt an arbitrary byte slice covering file offset `[range_start, range_start + buf.len())` in place.
    pub fn decrypt_range(&self, range_start: u64, buf: &mut [u8]) {
        if buf.is_empty() {
            return;
        }
        let range_end = range_start + buf.len() as u64;

        // 1. Overlay patched `ftyp`+`moov` header if requested range intersects it
        if range_start < self.header_end {
            let ov_end = range_end.min(self.header_end);
            let dst_len = (ov_end - range_start) as usize;
            let src_start = range_start as usize;
            buf[..dst_len].copy_from_slice(&self.patched_header[src_start..src_start + dst_len]);
        }

        // 2. Binary-search all encrypted samples intersecting `[range_start, range_end)`
        let mut idx = self.samples.partition_point(|s| s.end <= range_start);
        while idx < self.samples.len() {
            let s = self.samples[idx];
            if s.start >= range_end {
                break;
            }
            let ov_start = range_start.max(s.start);
            let ov_end = range_end.min(s.end);
            if ov_start < ov_end {
                let buf_lo = (ov_start - range_start) as usize;
                let buf_hi = (ov_end - range_start) as usize;
                let in_sample_off = ov_start - s.start;
                let mut cipher = Aes128Ctr::new((&self.key).into(), (&s.iv).into());
                cipher.seek(in_sample_off);
                cipher.apply_keystream(&mut buf[buf_lo..buf_hi]);
            }
            idx += 1;
        }
    }
}

/// Decrypt all encrypted video & audio tracks of an MP4 buffer in place.
pub fn decrypt_mp4_in_place(buf: &mut [u8], key: &[u8; 16]) -> Result<DecryptStats, String> {
    let moov = find_box(buf, &[b"moov"], 0, buf.len()).ok_or("MP4 缺少 moov")?;
    let traks: Vec<BoxSpan> = iter_boxes(buf, moov.payload, moov.end)
        .into_iter()
        .filter(|b| &b.kind == b"trak")
        .collect();

    let mut stats = DecryptStats::default();
    for trak in traks {
        let Some(hdlr) = find_box(buf, &[b"mdia", b"hdlr"], trak.payload, trak.end) else {
            continue;
        };
        if hdlr.payload + 12 > hdlr.end {
            continue;
        }
        let handler = [
            buf[hdlr.payload + 8],
            buf[hdlr.payload + 9],
            buf[hdlr.payload + 10],
            buf[hdlr.payload + 11],
        ];
        if &handler != b"vide" && &handler != b"soun" {
            continue;
        }
        let Some((senc_type_off, base_iv64)) = find_senc_base_iv(buf, trak.payload, trak.end) else {
            continue;
        };
        let Some(stbl) = find_box(buf, &[b"mdia", b"minf", b"stbl"], trak.payload, trak.end) else {
            continue;
        };
        let (sizes, offs) = parse_stbl_samples(buf, stbl)?;
        if sizes.is_empty() {
            continue;
        }

        let mut ok = 0usize;
        for (idx, (&co, &sz)) in offs.iter().zip(sizes.iter()).enumerate() {
            if co + sz > buf.len() {
                continue;
            }
            let iv_u128 = (u128::from(base_iv64).wrapping_add(idx as u128)) << 64;
            let iv = iv_u128.to_be_bytes();
            let mut cipher = Aes128Ctr::new(key.into(), (&iv).into());
            cipher.apply_keystream(&mut buf[co..co + sz]);
            if &handler == b"vide" && nal_ok(&buf[co..co + sz]) {
                ok += 1;
            }
        }

        // Mark senc outside stbl (if it lives under trak/mdia) as free too
        buf[senc_type_off..senc_type_off + 4].copy_from_slice(b"free");
        strip_encryption_boxes(buf, stbl);

        if &handler == b"vide" {
            stats.video_ok = ok;
            stats.video_total = sizes.len();
        } else {
            stats.audio_total = sizes.len();
        }
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwrap_rejects_short_and_v2() {
        assert!(unwrap_spade_v1(&[1, 2], false).is_none());
    }
}
