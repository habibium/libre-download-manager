//! Files that are only compressed, most of them with a tar archive inside.

use std::io::{self, BufRead, BufReader, Cursor, Read};

use bzip2::bufread::BzDecoder;
use flate2::bufread::GzDecoder;
use lzma_rust2::XzReader;
use ruzstd::decoding::errors::{FrameDecoderError, ReadFrameHeaderError};
use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};

use crate::folder::{Folder, Traits};
use crate::{Error, Meter, decoding, folder_name, read_up_to, split, tar};

const BUFFER: usize = 128 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Gzip,
    Bzip2,
    Xz,
    Zstd,
}

impl Method {
    pub fn of(start: &[u8]) -> Option<Self> {
        Some(match start {
            [0x1f, 0x8b, 8, ..] => Self::Gzip,
            [b'B', b'Z', b'h', b'1'..=b'9', ..] => Self::Bzip2,
            [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => Self::Xz,
            [0x28, 0xb5, 0x2f, 0xfd, ..] | [0x50..=0x5f, 0x2a, 0x4d, 0x18, ..] => Self::Zstd,
            _ => return None,
        })
    }

    /// `memory` in bytes.
    pub fn decoder<'a>(self, source: impl BufRead + 'a, memory: usize) -> Box<dyn Read + 'a> {
        match self {
            Self::Gzip => Box::new(Members::new(source, GzipMember)),
            Self::Bzip2 => Box::new(Members::new(source, Bzip2Member)),
            Self::Xz => {
                let kilobytes = u32::try_from(memory / 1024).unwrap_or(u32::MAX - 1);
                Box::new(XzReader::new_mem_limit(source, true, kilobytes))
            }
            Self::Zstd => Box::new(Members::new(source, ZstdFrame { memory: memory as u64 })),
        }
    }
}

pub fn unpack(source: Meter<'_>, method: Method, name: &str, folder: &mut Folder<'_>) -> Result<(), Error> {
    let source = BufReader::with_capacity(BUFFER, source);
    let mut content = method.decoder(source, folder.memory());
    let mut start = vec![0; tar::BLOCK];
    let length = read_up_to(&mut content, &mut start).map_err(decoding)?;
    start.truncate(length);
    let is_tar = tar::is_header(&start);
    let mut content = BufReader::with_capacity(BUFFER, Cursor::new(start).chain(content));
    if is_tar {
        tar::unpack(&mut content, folder)?;
        // Checksums are at the end.
        return drain(&mut content, folder);
    }
    if split(name).is_some_and(|(_, ending)| ending.starts_with('t')) {
        return Err(Error::Damaged);
    }
    folder.add_file(folder_name(name), Traits::default(), None, &mut content)
}

fn drain(content: &mut dyn BufRead, folder: &mut Folder<'_>) -> Result<(), Error> {
    loop {
        let read = content.fill_buf().map_err(decoding)?.len();
        if read == 0 {
            return Ok(());
        }
        folder.count(read as u64)?;
        content.consume(read);
    }
}

/// One of the parts that a compressed file may consist of, each of them complete in itself.
trait Member<R> {
    type Decoder: Read;

    /// Whether another one begins here. Anything else after a complete part is left alone, as the usual
    /// programs do.
    fn begins(&self, start: &[u8]) -> bool;

    /// `None` if there is nothing in it.
    fn open(&self, source: R) -> io::Result<Result<Self::Decoder, R>>;

    fn close(&self, decoder: Self::Decoder) -> io::Result<R>;
}

struct Members<R, M: Member<R>> {
    member: M,
    source: Option<R>,
    decoder: Option<M::Decoder>,
}

impl<R, M: Member<R>> Members<R, M> {
    fn new(source: R, member: M) -> Self {
        Self { member, source: Some(source), decoder: None }
    }
}

impl<R: BufRead, M: Member<R>> Read for Members<R, M> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        loop {
            if let Some(decoder) = &mut self.decoder {
                match decoder.read(buffer)? {
                    0 => {}
                    read => return Ok(read),
                }
            }
            if let Some(decoder) = self.decoder.take() {
                self.source = Some(self.member.close(decoder)?);
            }
            let Some(mut source) = self.source.take() else { return Ok(0) };
            if !self.member.begins(source.fill_buf()?) {
                return Ok(0);
            }
            match self.member.open(source)? {
                Ok(decoder) => self.decoder = Some(decoder),
                Err(source) => self.source = Some(source),
            }
        }
    }
}

struct GzipMember;

impl<R: BufRead> Member<R> for GzipMember {
    type Decoder = GzDecoder<R>;

    fn begins(&self, start: &[u8]) -> bool {
        start.starts_with(&[0x1f, 0x8b])
    }

    fn open(&self, source: R) -> io::Result<Result<GzDecoder<R>, R>> {
        Ok(Ok(GzDecoder::new(source)))
    }

    fn close(&self, decoder: GzDecoder<R>) -> io::Result<R> {
        Ok(decoder.into_inner())
    }
}

struct Bzip2Member;

impl<R: BufRead> Member<R> for Bzip2Member {
    type Decoder = BzDecoder<R>;

    fn begins(&self, start: &[u8]) -> bool {
        start.starts_with(b"BZh")
    }

    fn open(&self, source: R) -> io::Result<Result<BzDecoder<R>, R>> {
        Ok(Ok(BzDecoder::new(source)))
    }

    fn close(&self, decoder: BzDecoder<R>) -> io::Result<R> {
        Ok(decoder.into_inner())
    }
}

struct ZstdFrame {
    memory: u64,
}

struct ZstdDecoder<R> {
    decoder: FrameDecoder,
    source: R,
}

impl<R: BufRead> Read for ZstdDecoder<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.decoder.can_collect() == 0 && !self.decoder.is_finished() {
            self.decoder
                .decode_blocks(&mut self.source, BlockDecodingStrategy::UptoBlocks(1))
                .map_err(io::Error::other)?;
        }
        self.decoder.read(buffer)
    }
}

impl<R: BufRead> Member<R> for ZstdFrame {
    type Decoder = ZstdDecoder<R>;

    fn begins(&self, start: &[u8]) -> bool {
        Method::of(start) == Some(Method::Zstd)
    }

    fn open(&self, mut source: R) -> io::Result<Result<Self::Decoder, R>> {
        let mut decoder = FrameDecoder::new();
        decoder.set_max_window_size(self.memory);
        match decoder.init(&mut source) {
            Ok(()) => Ok(Ok(ZstdDecoder { decoder, source })),
            Err(FrameDecoderError::ReadFrameHeaderError(ReadFrameHeaderError::SkipFrame {
                length, ..
            })) => {
                let length = u64::from(length);
                match io::copy(&mut (&mut source).take(length), &mut io::sink())? == length {
                    true => Ok(Err(source)),
                    false => Err(io::ErrorKind::UnexpectedEof.into()),
                }
            }
            Err(FrameDecoderError::WindowSizeTooBig { .. }) => Err(io::ErrorKind::OutOfMemory.into()),
            Err(error) => Err(io::Error::other(error)),
        }
    }

    fn close(&self, ZstdDecoder { decoder, source }: Self::Decoder) -> io::Result<R> {
        match decoder.get_checksum_from_data() {
            Some(expected) if Some(expected) != decoder.get_calculated_checksum() => {
                Err(io::ErrorKind::InvalidData.into())
            }
            _ => Ok(source),
        }
    }
}
