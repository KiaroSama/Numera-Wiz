//! Observe the one canonical MP4 cover from the already-held ordinary file.
use super::{box_header, check_cancel, io_error, read_at};
use nw_domain::{DomainError, Result, cover_add::MAX_BYTES, cover_extract::ImageFormat};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
};
use tokio_util::sync::CancellationToken;

const ITUNES_HANDLER: &[u8; 16] = b"\0\0\0\0\0\0\0\0mdirappl";
const MDTA_HANDLER: &[u8; 16] = b"\0\0\0\0\0\0\0\0mdta\0\0\0\0";
const MDTA_ARTWORK: &[u8] = b"com.apple.quicktime.artwork";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CoverAtom {
    pub(crate) format: ImageFormat,
    pub(crate) bytes: u64,
    pub(crate) sha256: String,
}

/// Keep the descriptor positioned exactly as the caller supplied it.
pub(crate) fn inspect(file: &mut File, cancel: &CancellationToken) -> Result<Option<CoverAtom>> {
    let position = file.stream_position().map_err(io_error)?;
    let length = file.metadata().map_err(io_error)?.len();
    let result = Observer {
        file: &mut *file,
        cancel,
        boxes: 0,
        movie: false,
        user_data: false,
        metadata: false,
        items: false,
        cover: None,
    }
    .finish(length);
    file.seek(SeekFrom::Start(position)).map_err(io_error)?;
    result
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Root,
    Movie,
    UserData,
    Metadata,
    Items,
    Other,
}

struct Observer<'a> {
    file: &'a mut File,
    cancel: &'a CancellationToken,
    boxes: u32,
    movie: bool,
    user_data: bool,
    metadata: bool,
    items: bool,
    cover: Option<CoverAtom>,
}

impl Observer<'_> {
    fn finish(mut self, length: u64) -> Result<Option<CoverAtom>> {
        check_cancel(self.cancel)?;
        self.scan(0, length, Scope::Root, 0)?;
        if !self.movie {
            return Err(unsupported());
        }
        check_cancel(self.cancel)?;
        Ok(self.cover)
    }

    fn header(&mut self, start: u64, end: u64) -> Result<([u8; 4], u64, u64)> {
        check_cancel(self.cancel)?;
        self.boxes += 1;
        if self.boxes > 100_000 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "MP4 cover inspection exceeded 100000 boxes",
            ));
        }
        box_header(self.file, start, end)
    }

    fn scan(&mut self, mut start: u64, end: u64, scope: Scope, depth: usize) -> Result<()> {
        if depth > 32 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "MP4 cover inspection nesting exceeded 32",
            ));
        }
        while start < end {
            let (kind, content, next) = self.header(start, end)?;
            match &kind {
                b"moov" if scope == Scope::Root => {
                    unique(&mut self.movie)?;
                    self.scan(content, next, Scope::Movie, depth + 1)?;
                }
                b"udta" if scope == Scope::Movie => {
                    unique(&mut self.user_data)?;
                    self.scan(content, next, Scope::UserData, depth + 1)?;
                }
                b"meta" if scope == Scope::UserData => {
                    unique(&mut self.metadata)?;
                    self.scan_metadata(content, next, depth + 1)?;
                }
                b"ilst" if scope == Scope::Metadata => {
                    unique(&mut self.items)?;
                    self.scan(content, next, Scope::Items, depth + 1)?;
                }
                b"covr" if scope == Scope::Items && self.cover.is_none() => {
                    if content - start != 8 || read_at::<4>(self.file, start)? == [0; 4] {
                        return Err(unsupported());
                    }
                    self.cover = Some(self.cover_data(content, next)?);
                }
                b"moov" | b"hoov" | b"cmov" | b"meta" | b"ilst" | b"covr" | b"keys" => {
                    return Err(unsupported());
                }
                b"free" => {
                    // FFmpeg can retry a free box as a movie when it starts with a movie header.
                    if next - content >= 8
                        && matches!(&read_at::<8>(self.file, content)?[4..], b"mvhd" | b"cmov")
                    {
                        return Err(unsupported());
                    }
                }
                _ if scope == Scope::Metadata => return Err(unsupported()),
                b"trak" | b"mdia" | b"minf" | b"dinf" | b"edts" | b"mvex" | b"stbl" | b"moof"
                | b"traf" | b"tref" | b"udta" | b"sinf" | b"schi" => {
                    self.scan(content, next, Scope::Other, depth + 1)?;
                }
                _ => {}
            }
            start = next;
        }
        Ok(())
    }

    fn scan_metadata(&mut self, start: u64, end: u64, depth: usize) -> Result<()> {
        if end - start < 4 || read_at::<4>(self.file, start)? != [0; 4] {
            return Err(unsupported());
        }
        let (kind, content, next) = self.header(start + 4, end)?;
        if kind != *b"hdlr" || next - content < 16 {
            return Err(unsupported());
        }
        match &read_at::<16>(self.file, content)? {
            ITUNES_HANDLER => self.scan(next, end, Scope::Metadata, depth),
            MDTA_HANDLER => self.scan_mdta(next, end),
            _ => Err(unsupported()),
        }
    }

    // A plain QuickTime metadata table can appear on admitted sources without
    // covers. An artwork alias can conceal a cover from the decoder probe.
    fn scan_mdta(&mut self, start: u64, end: u64) -> Result<()> {
        let (kind, body, keys_end) = self.header(start, end)?;
        if kind != *b"keys" || keys_end - body < 8 || read_at::<4>(self.file, body)? != [0; 4] {
            return Err(unsupported());
        }
        let count = u32::from_be_bytes(read_at::<4>(self.file, body + 4)?);
        if count > 4096 {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "MP4 cover inspection exceeded 4096 metadata keys",
            ));
        }
        let mut position = body + 8;
        let mut key_buffer = [0; 128];
        for _ in 0..count {
            let (namespace, content, next) = self.header(position, keys_end)?;
            let size = next - content;
            if namespace != *b"mdta"
                || content - position != 8
                || read_at::<4>(self.file, position)? == [0; 4]
                || !(1..=key_buffer.len() as u64).contains(&size)
            {
                return Err(unsupported());
            }
            let key = &mut key_buffer[..size as usize];
            self.file.seek(SeekFrom::Start(content)).map_err(io_error)?;
            self.file.read_exact(key).map_err(io_error)?;
            let key: &[u8] = key;
            if !key.iter().all(u8::is_ascii_graphic) || key == MDTA_ARTWORK {
                return Err(unsupported());
            }
            position = next;
        }
        if position != keys_end {
            return Err(unsupported());
        }
        let (kind, mut item, list_end) = self.header(keys_end, end)?;
        if kind != *b"ilst" || list_end != end {
            return Err(unsupported());
        }
        while item < list_end {
            let (index, _, next) = self.header(item, list_end)?;
            if !(1..=count).contains(&u32::from_be_bytes(index)) {
                return Err(unsupported());
            }
            item = next;
        }
        Ok(())
    }

    fn cover_data(&mut self, start: u64, end: u64) -> Result<CoverAtom> {
        let (kind, content, next) = self.header(start, end)?;
        // FFmpeg's iTunes cover reader expects one explicit 32-bit data box.
        if kind != *b"data"
            || next != end
            || content - start != 8
            || read_at::<4>(self.file, start)? == [0; 4]
            || next - content < 8
        {
            return Err(unsupported());
        }
        let tag = read_at::<8>(self.file, content)?;
        let format = match tag {
            [0, 0, 0, 13, 0, 0, 0, 0] => ImageFormat::Jpeg,
            [0, 0, 0, 14, 0, 0, 0, 0] => ImageFormat::Png,
            _ => return Err(unsupported()),
        };
        let payload = content + 8;
        let bytes = next - payload;
        if bytes > MAX_BYTES {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "MP4 cover payload may contain at most 32 MiB",
            ));
        }
        self.check_envelope(format, payload, next)?;
        self.file.seek(SeekFrom::Start(payload)).map_err(io_error)?;
        let mut hash = Sha256::new();
        let mut remaining = bytes;
        let mut chunk = [0; 16 * 1024];
        while remaining != 0 {
            check_cancel(self.cancel)?;
            let count = remaining.min(chunk.len() as u64) as usize;
            self.file
                .read_exact(&mut chunk[..count])
                .map_err(io_error)?;
            hash.update(&chunk[..count]);
            remaining -= count as u64;
        }
        Ok(CoverAtom {
            format,
            bytes,
            sha256: hex::encode(hash.finalize()),
        })
    }

    fn check_envelope(&mut self, format: ImageFormat, start: u64, end: u64) -> Result<()> {
        let valid = match format {
            ImageFormat::Png => {
                end - start >= 20
                    && read_at::<8>(self.file, start)?.as_slice() == super::PNG_SIGNATURE
                    && read_at::<12>(self.file, end - 12)? == *b"\0\0\0\0IEND\xaeB`\x82"
            }
            ImageFormat::Jpeg => {
                end - start >= 5
                    && read_at::<3>(self.file, start)? == [0xff, 0xd8, 0xff]
                    && read_at::<2>(self.file, end - 2)? == [0xff, 0xd9]
            }
        };
        if !valid {
            return Err(unsupported());
        }
        Ok(())
    }
}

fn unique(seen: &mut bool) -> Result<()> {
    if std::mem::replace(seen, true) {
        return Err(unsupported());
    }
    Ok(())
}

fn unsupported() -> DomainError {
    DomainError::new(
        "COVER_UNSUPPORTED",
        "MP4 cover editing requires one unambiguous iTunes PNG or JPEG cover layout",
    )
}

#[cfg(test)]
pub(super) use tests::exercise;
#[cfg(test)]
mod tests;
