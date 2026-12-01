//! Validate the staged SubRip cues before they reach libass.

use super::{MAX_SUBTITLE_BYTES, Result, io_error, unsupported_text};
use nw_domain::DomainError;
use nw_platform::files::SourceStamp;
use std::io::Read;

fn has_inline_style(text: &str) -> bool {
    // Libass also accepts overrides with spaces or text before the first command.
    let has_override = text
        .split_inclusive('}')
        .filter_map(|part| part.strip_suffix('}'))
        .filter_map(|part| part.split_once('{'))
        .any(|(_, commands)| commands.contains('\\'));
    let has_tag = text
        .split_inclusive('>')
        .filter_map(|part| part.strip_suffix('>'))
        .filter_map(|part| part.rsplit_once('<'))
        .filter_map(|(_, tag)| tag.trim_start_matches('/').split_ascii_whitespace().next())
        .any(|name| {
            ["font", "b", "i", "s", "u", "br", "br/"]
                .iter()
                .any(|tag| name.eq_ignore_ascii_case(tag))
        });
    let bytes = text.as_bytes();
    has_override
        || has_tag
        || bytes
            .windows(2)
            .any(|pair| pair[0] == b'\\' && b"Nnh".contains(&pair[1]))
        || bytes
            .windows(3)
            .any(|part| part[0] == b'{' && part[2] == b':' && b"CcFfoPSsYy".contains(&part[1]))
        || text.split(['\r', '\n']).any(|line| {
            line.split_once("-->")
                .is_some_and(|(_, fields)| fields.contains(" X1:"))
        })
}

pub(super) fn verify(source: &SourceStamp) -> Result<()> {
    let limit = MAX_SUBTITLE_BYTES as u64;
    let mut bytes = Vec::new();
    source
        .try_clone_file()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    source.revalidate()?;
    if bytes.is_empty() || bytes.len() > MAX_SUBTITLE_BYTES {
        return Err(unsupported_text());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| unsupported_text())?;
    if text
        .chars()
        .any(|ch| ch.is_control() && !matches!(ch, '\r' | '\n' | '\t'))
    {
        return Err(unsupported_text());
    }
    if has_inline_style(text) {
        return Err(DomainError::new(
            "SUBTITLE_STYLE_UNSUPPORTED",
            "Use plain SubRip cues for this burn profile. Remove inline formatting, styling commands and positioning overrides.",
        ));
    }
    Ok(())
}
