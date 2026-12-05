//! Exact canonical encoder tags for the marked generic Matroska staging route.
use crate::{admission, muxing::expected_container_tags, output_profile::OutputProfile};
use nw_domain::{
    DomainError, Result,
    mux::CleanResolution,
    records::{Asset, Plan},
};
use nw_platform::files::{SourceStamp, io_error};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};
use tokio_util::sync::CancellationToken;

const PLACEHOLDER: &str = "nwencod";
const WIRE_PLACEHOLDER: &[u8; 7] = b"NWENCOD";
const ENCODER: &[u8; 7] = b"ENCODER";
const MAX_VALUE: usize = 4096;
const MAX_TAG_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ELEMENTS: u32 = 65_536;

pub(super) struct Recipe(String);

impl Recipe {
    pub(super) fn select(
        source: &Asset,
        resolution: &CleanResolution,
        profile: OutputProfile,
    ) -> Option<Self> {
        if profile != OutputProfile::Matroska
            || admission::frozen_demuxer(&source.probe.format).ok()? != "matroska"
        {
            return None;
        }
        let value = resolution
            .chapter_import
            .as_ref()
            .and_then(|import| import.global_tags.get("encoder"))
            .or_else(|| {
                resolution
                    .preservation
                    .global_tags
                    .then(|| source.probe.global_tags.get("encoder"))
                    .flatten()
            })?;
        if value.is_empty()
            || value.len() > MAX_VALUE
            || value.contains('\0')
            || standard_writer(value)
        {
            return None;
        }
        let tags = expected_container_tags(source, resolution);
        if tags.keys().any(|key| {
            key.eq_ignore_ascii_case(PLACEHOLDER)
                || key
                    .get(..8)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("encoder-"))
        }) {
            return None;
        }
        Some(Self(value.clone()))
    }

    fn options(&self) -> [String; 6] {
        [
            "-fflags".into(),
            "+bitexact".into(),
            "-write_crc32".into(),
            "0".into(),
            "-metadata".into(),
            format!("{PLACEHOLDER}={}", self.0),
        ]
    }

    pub(super) fn lower(&self, mut argv: Vec<String>) -> Vec<String> {
        let output = argv.len() - 3;
        argv.splice(output..output, self.options());
        argv
    }

    pub(super) fn approved(plan: &Plan) -> Option<Self> {
        let recipe = Self::select(&plan.source, &plan.resolution, OutputProfile::Matroska)?;
        let mut suffix = recipe.options().to_vec();
        suffix.extend(["-f".into(), "matroska".into(), "@owned_staging@".into()]);
        plan.argv_template.ends_with(&suffix).then_some(recipe)
    }

    pub(super) fn apply(
        self,
        mut file: File,
        path: &Path,
        cancel: &CancellationToken,
    ) -> Result<SourceStamp> {
        let before = SourceStamp::capture_open_resolved(path, file.try_clone().map_err(io_error)?)?;
        let original_object = before.object_identity()?;
        let length = before.byte_len()?;
        let offset = locate(&mut file, length, self.0.as_bytes(), cancel)?;
        check_cancel(cancel)?;
        before.revalidate()?;
        if &at::<7>(&mut file, offset)? != WIRE_PLACEHOLDER {
            return Err(invalid());
        }
        file.seek(SeekFrom::Start(offset)).map_err(io_error)?;
        file.write_all(ENCODER).map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        if &at::<7>(&mut file, offset)? != ENCODER {
            return Err(invalid());
        }
        let after = SourceStamp::capture_open_resolved(path, file)?;
        after.require_object(&original_object)?;
        if after.byte_len()? != length {
            return Err(invalid());
        }
        Ok(after)
    }
}

fn standard_writer(value: &str) -> bool {
    let Some(version) = value.strip_prefix("Lavf") else {
        return false;
    };
    version.is_empty()
        || (version.split('.').count() == 3
            && version
                .split('.')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())))
}

fn invalid() -> DomainError {
    DomainError::new(
        "VERIFICATION_FAILED",
        "Owned Matroska staging does not contain one exact writable global encoder tag",
    )
}

fn check_cancel(cancel: &CancellationToken) -> Result<()> {
    if cancel.is_cancelled() {
        return Err(DomainError::new(
            "CANCELLED",
            "Cancelled before verifying Matroska staging metadata",
        ));
    }
    Ok(())
}

fn at<const N: usize>(file: &mut File, pos: u64) -> Result<[u8; N]> {
    file.seek(SeekFrom::Start(pos)).map_err(io_error)?;
    let mut data = [0; N];
    file.read_exact(&mut data).map_err(io_error)?;
    Ok(data)
}

#[derive(Clone, Copy)]
struct Element {
    id: u64,
    start: u64,
    end: u64,
}
impl Element {
    fn len(self) -> u64 {
        self.end - self.start
    }
}

struct Reader<'a> {
    file: &'a mut File,
    cancel: &'a CancellationToken,
    remaining: u32,
}
impl Reader<'_> {
    fn vint(&mut self, pos: u64, limit: u64, id: bool) -> Result<(u64, u64)> {
        if pos >= limit {
            return Err(invalid());
        }
        let [first] = at(self.file, pos)?;
        let width = first.leading_zeros() + 1;
        if width > (if id { 4 } else { 8 }) || u64::from(width) > limit - pos {
            return Err(invalid());
        }
        let mut value = u64::from(first);
        if !id {
            value &= 0xFFu64 >> width;
        }
        for _ in 1..width {
            let mut byte = [0];
            self.file.read_exact(&mut byte).map_err(io_error)?;
            value = (value << 8) | u64::from(byte[0]);
        }
        if !id && value == (1 << (7 * width)) - 1 {
            return Err(invalid());
        }
        Ok((value, pos + u64::from(width)))
    }

    fn next(&mut self, pos: &mut u64, end: u64) -> Result<Option<Element>> {
        if *pos == end {
            return Ok(None);
        }
        check_cancel(self.cancel)?;
        self.remaining = self.remaining.checked_sub(1).ok_or_else(invalid)?;
        let (id, next) = self.vint(*pos, end, true)?;
        let (length, start) = self.vint(next, end, false)?;
        if id == 0xBF || length > end - start {
            return Err(invalid());
        }
        *pos = start + length;
        Ok(Some(Element {
            id,
            start,
            end: *pos,
        }))
    }

    fn locate_global(&mut self, tags: Element, expected: &[u8]) -> Result<u64> {
        if tags.len() > MAX_TAG_BYTES {
            return Err(invalid());
        }
        let mut candidate = None;
        let mut cursor = tags.start;
        while let Some(tag) = self.next(&mut cursor, tags.end)? {
            if tag.id != 0x7373 {
                return Err(invalid());
            }
            let mut child = tag.start;
            let targets = self
                .next(&mut child, tag.end)?
                .filter(|item| item.id == 0x63C0)
                .ok_or_else(invalid)?;
            if targets.len() != 0 {
                let mut start = targets.start;
                let target = self.next(&mut start, targets.end)?.ok_or_else(invalid)?;
                if !matches!(target.id, 0x63C5 | 0x63C9 | 0x63C4 | 0x63C6)
                    || target.len() != 8
                    || start != targets.end
                    || at::<8>(self.file, target.start)? == [0; 8]
                {
                    return Err(invalid());
                }
                continue;
            }
            while let Some(simple) = self.next(&mut child, tag.end)? {
                if simple.id != 0x67C8 {
                    return Err(invalid());
                }
                let mut offset = simple.start;
                let name = self
                    .next(&mut offset, simple.end)?
                    .filter(|item| item.id == 0x45A3)
                    .ok_or_else(invalid)?;
                if name.len() != 7 {
                    continue;
                }
                let key = at::<7>(self.file, name.start)?;
                if key.eq_ignore_ascii_case(ENCODER) {
                    return Err(invalid());
                }
                if !key.eq_ignore_ascii_case(WIRE_PLACEHOLDER) {
                    continue;
                }
                let value = self
                    .next(&mut offset, simple.end)?
                    .filter(|item| item.id == 0x4487)
                    .ok_or_else(invalid)?;
                if offset != simple.end {
                    return Err(invalid());
                }
                if candidate.is_some()
                    || &key != WIRE_PLACEHOLDER
                    || value.len() != expected.len() as u64
                {
                    return Err(invalid());
                }
                let mut actual = vec![0; expected.len()];
                self.file
                    .seek(SeekFrom::Start(value.start))
                    .map_err(io_error)?;
                self.file.read_exact(&mut actual).map_err(io_error)?;
                if actual.as_slice() != expected {
                    return Err(invalid());
                }
                candidate = Some(name.start);
            }
        }
        candidate.ok_or_else(invalid)
    }
}

fn locate(
    file: &mut File,
    length: u64,
    expected: &[u8],
    cancel: &CancellationToken,
) -> Result<u64> {
    let mut reader = Reader {
        file,
        cancel,
        remaining: MAX_ELEMENTS,
    };
    let mut cursor = 0;
    reader
        .next(&mut cursor, length)?
        .filter(|item| item.id == 0x1A45DFA3)
        .ok_or_else(invalid)?;
    let segment = reader
        .next(&mut cursor, length)?
        .filter(|item| item.id == 0x18538067)
        .ok_or_else(invalid)?;
    if cursor != length {
        return Err(invalid());
    }
    let mut pos = segment.start;
    let mut tags = None;
    while let Some(item) = reader.next(&mut pos, segment.end)? {
        if item.id == 0x1254C367 && tags.replace(item).is_some() {
            return Err(invalid());
        }
    }
    reader.locate_global(tags.ok_or_else(invalid)?, expected)
}
