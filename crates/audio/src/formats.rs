//! Ogg Vorbis and FLAC read a piece at a time, for sounds played as they are read: craft-audio
//! decodes their packets and frames (`vorbis::decoder`, `flac::Decoder`), and this reads them
//! from the file one by one, so a long piece of music is never decoded or held whole.

use craft_audio::ByteSource;
use craft_audio::flac::{DecodeError, Decoder as FlacDecoder, StreamInfo};
use craft_audio::vorbis::decoder::Decoder as VorbisDecoder;

/// Where a sound's bytes come from: its file on the disk, or memory (a file in an exported
/// game's pack, or a test's).
pub(crate) enum Bytes {
    File(craft_audio::ReadSeekSource<std::fs::File>),
    Memory(Vec<u8>),
}

impl ByteSource for Bytes {
    fn len(&self) -> u64 {
        match self {
            Bytes::File(file) => file.len(),
            Bytes::Memory(bytes) => bytes.len() as u64,
        }
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
        match self {
            Bytes::File(file) => file.read_at(offset, buf),
            Bytes::Memory(bytes) => ByteSource::read_at(bytes.as_slice(), offset, buf),
        }
    }
}

/// The first Vorbis stream of an Ogg file, a packet at a time.
pub(crate) struct VorbisReader {
    bytes: Bytes,
    ogg: craft_audio::craft_media::ogg::OggFile,
    stream: usize,
    decoder: VorbisDecoder,
    /// The next packet to decode.
    next: usize,
    /// Samples given so far, and how many the stream holds when its last page says.
    given: u64,
    total: Option<u64>,
}

impl VorbisReader {
    /// Reads where the file's pages and packets are (not what they hold) and its headers; gives
    /// the bytes back when the file holds no Vorbis stream (Ogg Opus, say).
    pub(crate) fn open(bytes: Bytes) -> Result<Result<Self, Bytes>, String> {
        use craft_audio::craft_media::ogg;
        let file = ogg::open(&bytes).map_err(|e| e.to_string())?;
        let Some(stream) = file.stream_of(ogg::Codec::Vorbis) else { return Ok(Err(bytes)) };
        let Some([id, comment, setup, ..]) = file.streams.get(stream).map(|s| s.headers.as_slice()) else {
            return Err("the Vorbis stream has fewer than three headers".to_owned());
        };
        let decoder = VorbisDecoder::new(id, comment, setup).map_err(|e| e.to_string())?;
        let total = file.streams.get(stream).and_then(|s| s.last_granule).and_then(|g| u64::try_from(g).ok());
        Ok(Ok(Self { bytes, ogg: file, stream, decoder, next: 0, given: 0, total }))
    }

    pub(crate) fn rate(&self) -> u32 {
        self.decoder.identification().sample_rate
    }

    /// The samples of the next packets that give any, one `Vec` per channel; `None` at the end.
    /// A damaged packet is skipped, as a whole decode skips it; the end is cut where the last
    /// page says the stream ends.
    pub(crate) fn next_block(&mut self) -> Result<Option<Vec<Vec<f32>>>, String> {
        let count = self.ogg.streams.get(self.stream).map_or(0, |s| s.packets.len());
        while self.next < count {
            let packet = self.ogg.read_packet(&self.bytes, self.stream, self.next).map_err(|e| e.to_string())?;
            self.next += 1;
            let Ok(mut channels) = self.decoder.decode_packet(&packet) else { continue };
            if let Some(total) = self.total {
                let room = usize::try_from(total.saturating_sub(self.given)).unwrap_or(usize::MAX);
                for channel in &mut channels {
                    channel.truncate(room);
                }
            }
            let frames = channels.first().map_or(0, Vec::len);
            if frames == 0 {
                continue;
            }
            self.given += frames as u64;
            return Ok(Some(channels));
        }
        Ok(None)
    }

    /// Back to the start.
    pub(crate) fn restart(&mut self) {
        self.decoder.reset();
        self.next = 0;
        self.given = 0;
    }
}

/// Largest FLAC frame read, in bytes.
const MAX_FLAC_FRAME: usize = 16 << 20;
/// Bytes read from a FLAC file at a time, at least.
const FLAC_READ: usize = 64 << 10;

/// A FLAC file, a frame at a time.
pub(crate) struct FlacReader {
    bytes: Bytes,
    info: StreamInfo,
    decoder: FlacDecoder,
    /// Where the first frame starts, and the next one.
    first: u64,
    at: u64,
    /// Bytes read ahead, from `buffer_at` in the file.
    buffer: Vec<u8>,
    buffer_at: u64,
    /// Whole numbers of the stream's depth to -1 to 1.
    scale: f32,
}

fn read(bytes: &Bytes, at: u64, len: usize) -> Result<Vec<u8>, String> {
    let mut buf = vec![0; len];
    bytes.read_at(at, &mut buf).map_err(|e| e.to_string())?;
    Ok(buf)
}

impl FlacReader {
    /// Reads the file's metadata blocks (an ID3v2 tag in front is skipped) up to its first frame.
    pub(crate) fn open(bytes: Bytes) -> Result<Self, String> {
        let mut at = 0u64;
        let head = read(&bytes, 0, 10.min(usize::try_from(bytes.len()).unwrap_or(0)))?;
        if head.starts_with(b"ID3") && head.len() == 10 {
            if head[6..10].iter().any(|b| b & 0x80 != 0) {
                return Err("the ID3 tag in front has a bad size".to_owned());
            }
            at = 10 + head[6..10].iter().fold(0u64, |a, &b| a << 7 | u64::from(b));
        }
        if read(&bytes, at, 4)? != b"fLaC" {
            return Err("it is not a FLAC file".to_owned());
        }
        at += 4;
        let mut info = None;
        loop {
            let head = read(&bytes, at, 4)?;
            let length = usize::from(head[1]) << 16 | usize::from(head[2]) << 8 | usize::from(head[3]);
            if head[0] & 0x7f == 0 && info.is_none() {
                info = Some(StreamInfo::parse(&read(&bytes, at + 4, length.min(64))?).map_err(|e| e.to_string())?);
            } else if info.is_none() {
                return Err("STREAMINFO is not the first block".to_owned());
            }
            at += 4 + length as u64;
            if head[0] & 0x80 != 0 {
                break;
            }
        }
        let info = info.ok_or("the file has no STREAMINFO")?;
        if !(4..=32).contains(&info.bits_per_sample) || info.sample_rate == 0 {
            return Err("the file's STREAMINFO is not usable".to_owned());
        }
        let scale = 1.0 / (1u64 << (info.bits_per_sample - 1)) as f32;
        Ok(Self { bytes, info, decoder: FlacDecoder::new(info), first: at, at, buffer: Vec::new(), buffer_at: at, scale })
    }

    pub(crate) fn rate(&self) -> u32 {
        self.info.sample_rate
    }

    /// Makes sure `want` bytes from the next frame on are read (or all that is left).
    fn fill(&mut self, want: usize) -> Result<(), String> {
        let left = usize::try_from(self.bytes.len().saturating_sub(self.at)).unwrap_or(usize::MAX);
        let want = want.min(left);
        let have = usize::try_from((self.buffer_at + self.buffer.len() as u64).saturating_sub(self.at)).unwrap_or(0);
        if self.at >= self.buffer_at && have >= want {
            return Ok(());
        }
        let length = want.max(FLAC_READ).min(left);
        self.buffer = read(&self.bytes, self.at, length)?;
        self.buffer_at = self.at;
        Ok(())
    }

    /// The next frame's samples, one `Vec` per channel; `None` at the end of the frames.
    pub(crate) fn next_block(&mut self) -> Result<Option<Vec<Vec<f32>>>, String> {
        let mut want = (self.info.max_frame_size as usize).max(1024);
        loop {
            self.fill(want)?;
            let start = usize::try_from(self.at - self.buffer_at).unwrap_or(usize::MAX);
            let data = self.buffer.get(start..).unwrap_or_default();
            if data.len() < 2 || data[0] != 0xff || data[1] & 0xfe != 0xf8 {
                return Ok(None);
            }
            match self.decoder.decode_frame(data) {
                Ok(frame) => {
                    if frame.channels.len() != usize::from(self.info.channels) || frame.sample_rate != self.info.sample_rate {
                        return Err("the format changes inside the stream".to_owned());
                    }
                    self.at += frame.size as u64;
                    let scale = self.scale;
                    return Ok(Some(frame.channels.into_iter().map(|c| c.into_iter().map(|v| v as f32 * scale).collect()).collect()));
                }
                // The frame goes on past what is read: read more, up to the largest frame.
                Err(DecodeError::Truncated) if data.len() >= want && want < MAX_FLAC_FRAME => want = (want * 2).min(MAX_FLAC_FRAME),
                Err(error) => return Err(error.to_string()),
            }
        }
    }

    /// Back to the first frame.
    pub(crate) fn restart(&mut self) {
        self.at = self.first;
    }
}
