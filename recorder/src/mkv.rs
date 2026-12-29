//! Single-track Matroska muxer. A packet is a standard ZMBV frame in a SimpleBlock.
use std::io::{self, Seek, SeekFrom, Write};
use std::time::Duration;

const SCALE_NS: u64 = 100_000;
const UNKNOWN: [u8; 8] = [1, 255, 255, 255, 255, 255, 255, 255];

fn size(out: &mut Vec<u8>, len: usize) {
    let len = len as u64;
    let n = (64 - (len + 1).leading_zeros() as usize).div_ceil(7);
    out.extend_from_slice(&(len | (1 << (7 * n))).to_be_bytes()[8 - n..]);
}

fn item(out: &mut Vec<u8>, id: u32, value: &[u8]) {
    out.extend_from_slice(&id.to_be_bytes()[id.leading_zeros() as usize / 8..]);
    size(out, value.len());
    out.extend_from_slice(value);
}

fn uint(out: &mut Vec<u8>, id: u32, value: u64) {
    item(
        out,
        id,
        &value.to_be_bytes()[(value.leading_zeros() as usize / 8).min(7)..],
    );
}

fn track(w: usize, h: usize, fps: u32) -> Vec<u8> {
    // BITMAPINFOHEADER for V_MS/VFW/FOURCC. ZMBV's own header specifies BGR0.
    let mut bitmap = [0; 40];
    bitmap[..4].copy_from_slice(&40_u32.to_le_bytes());
    bitmap[4..8].copy_from_slice(&(w as u32).to_le_bytes());
    bitmap[8..12].copy_from_slice(&(h as u32).to_le_bytes());
    bitmap[12..20].copy_from_slice(b"\x01\x00\x20\x00ZMBV");
    bitmap[20..24].copy_from_slice(&((w * h * 4) as u32).to_le_bytes());
    let mut video = Vec::new();
    uint(&mut video, 0xb0, w as u64);
    uint(&mut video, 0xba, h as u64);
    let mut entry = Vec::new();
    uint(&mut entry, 0xd7, 1);
    uint(&mut entry, 0x73c5, 1);
    uint(&mut entry, 0x83, 1);
    uint(&mut entry, 0x9c, 0);
    uint(&mut entry, 0x23e383, 1_000_000_000 / fps as u64);
    item(&mut entry, 0x86, b"V_MS/VFW/FOURCC");
    item(&mut entry, 0x63a2, &bitmap);
    item(&mut entry, 0xe0, &video);
    let mut tracks = Vec::new();
    item(&mut tracks, 0xae, &entry);
    tracks
}

fn index(info: u64, tracks: u64, cues: u64) -> Vec<u8> {
    let mut entries = Vec::new();
    for (id, pos) in [
        (0x1549a966_u32, info),
        (0x1654ae6b, tracks),
        (0x1c53bb6b, cues),
    ] {
        let mut entry = Vec::new();
        item(&mut entry, 0x53ab, &id.to_be_bytes());
        item(&mut entry, 0x53ac, &pos.to_be_bytes());
        item(&mut entries, 0x4dbb, &entry);
    }
    let mut head = Vec::new();
    item(&mut head, 0x114d9b74, &entries);
    head
}

fn add_cue(cues: &mut Vec<u8>, ticks: u64, position: u64) {
    let mut pos = Vec::new();
    uint(&mut pos, 0xf7, 1);
    uint(&mut pos, 0xf1, position);
    let mut point = Vec::new();
    uint(&mut point, 0xb3, ticks);
    item(&mut point, 0xb7, &pos);
    item(cues, 0xbb, &point);
}

pub struct Matroska<W> {
    out: W,
    segment: u64,
    info: u64,
    tracks: u64,
    position: u64,
    cues: Vec<u8>,
    last: Option<u64>,
    cluster: u64,
    cluster_start: Option<u64>,
    header: Vec<u8>,
}

impl<W: Write + Seek> Matroska<W> {
    pub fn new(mut out: W, w: usize, h: usize, fps: u32) -> io::Result<Self> {
        if !crate::valid_dimensions(w, h) || !(1..=240).contains(&fps) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unsupported recording size or rate",
            ));
        }
        let mut ebml = Vec::new();
        uint(&mut ebml, 0x4286, 1);
        uint(&mut ebml, 0x42f7, 1);
        uint(&mut ebml, 0x42f2, 4);
        uint(&mut ebml, 0x42f3, 8);
        item(&mut ebml, 0x4282, b"matroska");
        uint(&mut ebml, 0x4287, 4);
        uint(&mut ebml, 0x4285, 2);
        let mut header = Vec::new();
        item(&mut header, 0x1a45dfa3, &ebml);
        header.extend_from_slice(&0x18538067_u32.to_be_bytes());
        header.extend_from_slice(&UNKNOWN);
        // Use Void for the index and duration until Stop. Interrupted files
        // still contain a streamable segment and all complete packets.
        let segment = header.len() as u64;
        let index_len = index(0, 0, 0).len();
        item(&mut header, 0xec, &vec![0; index_len - 2]);
        let info_pos = header.len() as u64 - segment;
        let mut info = Vec::new();
        uint(&mut info, 0x2ad7b1, SCALE_NS);
        item(&mut info, 0x4d80, b"ul-record");
        item(&mut info, 0x5741, b"ul-record");
        item(&mut info, 0xec, &[0; 9]);
        item(&mut header, 0x1549a966, &info);
        let tracks = header.len() as u64 - segment;
        item(&mut header, 0x1654ae6b, &track(w, h, fps));
        out.write_all(&header)?;
        Ok(Self {
            out,
            segment,
            info: info_pos,
            tracks,
            position: header.len() as u64 - segment,
            cues: Vec::new(),
            last: None,
            cluster: 0,
            cluster_start: None,
            header,
        })
    }

    /// Upper bound on the size of the finalized file if this packet is
    /// accepted. At most 22 bytes of cluster header, 13 of SimpleBlock,
    /// 27 of CuePoint and 12 of Cues header can still be added. The index,
    /// duration and segment size are patched in place.
    pub fn bound_after(&self, packet_bytes: usize) -> u64 {
        (self.segment + self.position + self.cues.len() as u64 + 74)
            .saturating_add(packet_bytes as u64)
    }

    pub fn write(&mut self, pts: Duration, packet: &[u8]) -> io::Result<()> {
        let ticks = ((pts.as_nanos() + SCALE_NS as u128 / 2) / SCALE_NS as u128) as u64;
        let key = packet.first().is_some_and(|flags| flags & 1 != 0);
        if packet.is_empty()
            || (self.last.is_none() && !key)
            || self.last.is_some_and(|t| ticks <= t)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid packet or timestamp",
            ));
        }
        self.last = Some(ticks);
        if key {
            add_cue(&mut self.cues, ticks, self.position);
        }
        let new_cluster = key || ticks - self.cluster > i16::MAX as u64;
        if new_cluster {
            self.close_cluster()?;
            self.cluster_start = Some(self.position);
        }
        let head = &mut self.header;
        head.clear();
        if new_cluster {
            head.extend_from_slice(&0x1f43b675_u32.to_be_bytes());
            head.extend_from_slice(&UNKNOWN);
            uint(head, 0xe7, ticks);
            self.cluster = ticks;
        }
        head.push(0xa3);
        size(head, packet.len() + 4);
        head.push(0x81);
        head.extend_from_slice(&((ticks - self.cluster) as i16).to_be_bytes());
        head.push(if key { 0x80 } else { 0 });
        self.position += (head.len() + packet.len()) as u64;
        self.out.write_all(head)?;
        self.out.write_all(packet)
    }

    fn close_cluster(&mut self) -> io::Result<()> {
        if let Some(offset) = self.cluster_start.take() {
            // Four bytes of ID and an eight-byte size precede the payload.
            let len = self.position - offset - 12;
            self.out.seek(SeekFrom::Start(self.segment + offset + 4))?;
            self.out.write_all(&(len | (1_u64 << 56)).to_be_bytes())?;
            self.out
                .seek(SeekFrom::Start(self.segment + self.position))?;
        }
        Ok(())
    }

    pub fn finish(mut self, duration: Duration) -> io::Result<W> {
        self.close_cluster()?;
        let ticks = duration.as_nanos() as f64 / SCALE_NS as f64;
        let mut cues = Vec::new();
        item(&mut cues, 0x1c53bb6b, &self.cues);
        self.out.write_all(&cues)?;
        let end = self.position + cues.len() as u64;
        self.out.seek(SeekFrom::Start(self.segment - 8))?;
        self.out.write_all(&(end | (1_u64 << 56)).to_be_bytes())?;
        self.out
            .write_all(&index(self.info, self.tracks, self.position))?;
        self.out
            .seek(SeekFrom::Start(self.segment + self.tracks - 11))?;
        let mut value = Vec::new();
        item(&mut value, 0x4489, &ticks.to_be_bytes());
        self.out.write_all(&value)?;
        self.out.seek(SeekFrom::Start(self.segment + end))?;
        self.out.flush()?;
        Ok(self.out)
    }
}
