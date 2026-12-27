// Format references: elmariolo/vice-versa (3d2d55b, game_icons.cpp and
// ringtone_sound.cpp), holdmysocks/SixNG. No bundled game assets.
// All input is local. The HTTP handler only permits an active caller's keys.
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
};
fn root() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("IFRUIT_GAME_DIR") {
        return Some(path.into());
    }
    #[cfg(target_os = "linux")]
    if let Ok(entries) = std::fs::read_dir("/proc/self/fd") {
        for path in entries
            .flatten()
            .filter_map(|e| std::fs::read_link(e.path()).ok())
        {
            if path.ends_with("audio.rpf") {
                return Some(path.parent()?.to_owned());
            }
        }
    }
    for path in [std::env::current_dir(), std::env::current_exe()]
        .into_iter()
        .flatten()
    {
        for dir in path.ancestors().take(7) {
            for candidate in [dir.to_owned(), dir.join("Game")] {
                if candidate.join("audio.rpf").is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}
pub(crate) fn load(key: &str) -> Option<Vec<u8>> {
    let root = root()?;
    if let Some(n) = key.strip_prefix("ring") {
        let &(at, len, track) = BANKS.get(n.parse::<usize>().ok()?.checked_sub(1)?)?;
        let bank = read(&mut File::open(root.join("audio.rpf")).ok()?, at, len)?;
        return opus(&bank, track);
    }
    let mut f = File::open(root.join("data/ttdb/ui/ttdb_ui.ttpf")).ok()?;
    portrait(&mut f, u64::from_str_radix(key, 16).ok()?)
}
fn read(f: &mut File, at: u64, len: usize) -> Option<Vec<u8>> {
    f.seek(SeekFrom::Start(at)).ok()?;
    let mut buf = vec![0; len];
    f.read_exact(&mut buf).ok()?;
    Some(buf)
}
fn word(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}
fn wide(b: &[u8], i: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(i..i + 8)?.try_into().ok()?))
}
fn short(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}

// Ordered as the game's player ringtone cues (see phone_audio).
const BANKS: [(u64, usize, usize); 10] = [
    (0x6903d1000, 129152, 0x14ba4f51),
    (0x690542000, 555136, 0x1d2445eb),
    (0x690484000, 262272, 0x1d4a159f),
    (0x690412000, 465024, 0x10759149),
    (0x6903a8000, 166016, 0x093754da),
    (0x6904c5000, 510080, 0x123f01f1),
    (0x6902be000, 276576, 0x0c9ce4ec),
    (0x690302000, 415872, 0x111d3411),
    (0x6903f1000, 133248, 0x11b5a6fd),
    (0x690368000, 260224, 0x1e812d35),
];
fn opus(b: &[u8], track: usize) -> Option<Vec<u8>> {
    use ogg::writing::{PacketWriteEndInfo::*, PacketWriter};
    if b.get(..4)? != b"ADAT" || short(b, 4)? != 1 {
        return None;
    }
    let waves = short(b, 8)?;
    let header = b.get(..word(b, 12)?)?;
    let infos = 16 + 2 * waves * (short(b, 6)? & 1) + 4 * (waves + 1);
    let mut at = infos + 4 * waves;
    let mut data = None;
    let mut fmt = None;
    for w in 0..waves {
        for _ in 0..(word(header, infos + 4 * w)? >> 29) {
            let desc = wide(header, at)?;
            at += 8;
            let pos = (desc & 0xfffffff) as usize;
            let chunk = b.get(pos..pos + ((desc >> 28) & 0xfffffff) as usize)?;
            match desc >> 56 {
                0x48 => fmt = Some(chunk),
                0x55 => data = Some(chunk),
                _ => {}
            }
        }
        if fmt.is_some() && data.is_some() {
            break;
        }
        fmt = None;
        data = None;
    }
    let fmt = fmt?;
    let count = word(fmt, 8)?;
    if !(1..=16).contains(&count) {
        return None;
    }
    let index = (0..count).find(|&n| word(fmt, 12 + 16 * n) == Some(track))?;
    let mut block = data?;
    let mut packets = Vec::new();
    while block.len() >= 24 * count {
        let frames = (0..count)
            .map(|n| word(block, 24 * n + 4))
            .collect::<Option<Vec<_>>>()?;
        let total = frames.iter().sum::<usize>();
        let start = (24 * count + 4 * total).next_multiple_of(2048);
        let off = start + 2048 * frames[..index].iter().sum::<usize>();
        for frame in block
            .get(off..off + 2048 * frames[index])?
            .as_chunks::<2048>()
            .0
        {
            let mut p = 0;
            while let Some(len) = short(frame, p) {
                if len == 0 {
                    break;
                }
                packets.push(frame.get(p + 2..p + 2 + len)?);
                p += 2 + len;
            }
        }
        block = block.get(start + 2048 * total..)?;
    }
    let channels = 1 + ((packets.first()?[0] >> 2) & 1);
    let mut out = Vec::new();
    let mut writer = PacketWriter::new(&mut out);
    let mut head = b"OpusHead\x01\x01\x38\x01\x80\xbb\x00\x00\x00\x00\x00".to_vec();
    head[9] = channels;
    writer.write_packet(head, 1, EndPage, 0).ok()?;
    writer
        .write_packet(&b"OpusTags\0\0\0\0\0\0\0\0"[..], 1, EndPage, 0)
        .ok()?;
    let mut samples = 0;
    for (i, &p) in packets.iter().enumerate() {
        let cfg = p[0] >> 3;
        let frame = match cfg {
            0..=11 => [480, 960, 1920, 2880][(cfg & 3) as usize],
            12..=15 => 480 << (cfg & 1),
            _ => 120 << (cfg & 3),
        };
        samples += frame
            * match p[0] & 3 {
                0 => 1,
                3 => u64::from(p.get(1)? & 63),
                _ => 2,
            };
        writer
            .write_packet(
                p,
                1,
                if i + 1 == packets.len() {
                    EndStream
                } else if i % 25 == 0 {
                    EndPage
                } else {
                    NormalPacket
                },
                samples,
            )
            .ok()?;
    }
    drop(writer);
    Some(out)
}

fn tiles(f: &mut File, table: &[u8], mut pos: usize, len: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(len);
    let entry = |i| -> Option<_> {
        let a = word(table, i)?;
        let b = word(table, i + 4)?;
        Some((
            (a & 0x3ffffff) << 8,
            4096 + (b & 0xfffff) * 16384 + (a >> 30) * 4096,
            b >> 20,
            (a >> 24) & 60,
        ))
    };
    for i in (0..table.len()).step_by(8) {
        let (offset, base, pad, codec) = entry(i)?;
        let (next, end, ..) = entry(i + 8)?;
        if pos < base || pos >= end {
            continue;
        }
        let size = next.checked_sub(offset + pad)?;
        let plain = end - base;
        if size > 8 << 20 || plain > 16 << 20 {
            return None;
        }
        let raw = read(f, offset as u64, size)?;
        let mut buf = Vec::new();
        match codec {
            0 => buf = raw,
            32 => {
                flate2::read::ZlibDecoder::new(&raw[..])
                    .take(plain as u64)
                    .read_to_end(&mut buf)
                    .ok()?;
            }
            _ => return None,
        }
        buf.resize(plain, 0);
        let n = (end - pos).min(len - out.len());
        out.extend_from_slice(buf.get(pos - base..pos - base + n)?);
        pos += n;
        if out.len() == len {
            return Some(out);
        }
    }
    None
}
fn portrait(f: &mut File, id: u64) -> Option<Vec<u8>> {
    let h = read(f, 0, 16)?;
    let n = word(&h, 4)?;
    if &h[..4] != b"RDS5" || !(2..=4_000_000).contains(&n) {
        return None;
    }
    let index = (16 + n * 8).next_multiple_of(256) as u64;
    let h = read(f, index, 16)?;
    let count = word(&h, 8)?;
    if &h[..4] != b"ETPF" || !(1..=1_000_000).contains(&count) {
        return None;
    }
    let mut lo = 0;
    let mut hi = count;
    let d = loop {
        if lo >= hi {
            return None;
        }
        let mid = (lo + hi) / 2;
        let value = wide(&read(f, index + 16 + (count * 16 + mid * 8) as u64, 8)?, 0)?;
        match value.cmp(&id) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            _ => break read(f, index + 16 + mid as u64 * 16, 16)?,
        }
    };
    let dims = word(&d, 0)?;
    let w = (dims & 16383) + 1;
    let h = ((dims >> 14) & 16383) + 1;
    let info = word(&d, 4)?;
    let fmt = (info >> 3) & 127;
    let tile = (info >> 24) & 15;
    if (info >> 20) & 15 != 2 || tile > 3 || w > 1024 || h > 1024 {
        return None;
    }
    let (size, order) = match (fmt, tile == 0) {
        (71 | 72, true) => (8, "xyxxyyxyxyxyx"),
        (71 | 72, false) => (8, "xyyxxyxyx"),
        (74 | 75 | 77 | 78 | 98 | 99, true) => (16, "xyxyyxyxyxyx"),
        (74 | 75 | 77 | 78 | 98 | 99, false) => (16, "yyxxyxyx"),
        (28 | 29 | 87 | 91, true) => (4, "xxyyxyyxyxyxyx"),
        (28 | 29 | 87 | 91, false) => (4, "xxyyyxyxyx"),
        _ => return None,
    };
    let side = if size == 4 { 1 } else { 4 };
    let bw = 1 << order.matches('x').count();
    let bh = 1 << order.matches('y').count();
    let across = w.div_ceil(side * bw);
    let table = read(f, 24, (n - 1) * 8)?;
    let data = tiles(
        f,
        &table,
        4096 * (1 + (word(&d, 8)? & 0x1fffff)),
        across * h.div_ceil(side * bh) * bw * bh * size,
    )?;
    let mut rgba = vec![0; w * h * 4];
    for y in 0..h.div_ceil(side) {
        for x in 0..w.div_ceil(side) {
            let mut xy = [x, y];
            let mut off = (y / bh * across + x / bw) * bw * bh;
            for (bit, axis) in order.bytes().enumerate() {
                let v = &mut xy[(axis - b'x') as usize];
                off |= (*v & 1) << bit;
                *v >>= 1;
            }
            let src = data.get(off * size..off * size + size)?;
            let mut px = [0; 64];
            match fmt {
                71 | 72 => bcdec_rs::bc1(src, &mut px, 16),
                74 | 75 => bcdec_rs::bc2(src, &mut px, 16),
                77 | 78 => bcdec_rs::bc3(src, &mut px, 16),
                98 | 99 => bcdec_rs::bc7(src, &mut px, 16),
                _ => {
                    px[..4].copy_from_slice(src);
                    if fmt >= 87 {
                        px.swap(0, 2)
                    }
                }
            }
            for row in 0..side.min(h - y * side) {
                let start = 4 * ((y * side + row) * w + x * side);
                let bytes = 4 * side.min(w - x * side);
                rgba[start..start + bytes].copy_from_slice(&px[16 * row..16 * row + bytes]);
            }
        }
    }
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.write_header().ok()?.write_image_data(&rgba).ok()?;
    Some(out)
}
