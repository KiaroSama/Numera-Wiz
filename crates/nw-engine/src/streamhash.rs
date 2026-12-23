//! Parse FFmpeg `streamhash` output across format versions 1 and 2.

const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

fn valid_sha256(value: &str) -> Option<String> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let lower = value.to_ascii_lowercase();
    (lower != EMPTY_SHA256).then_some(lower)
}

/// Parse non-empty SHA-256 stream hashes in expected output stream order.
///
/// Supports FFmpeg's legacy format version 1 (`0,v,SHA256=<hex>`) and
/// FFmpeg 9.1's default format version 2 (`#format: stream checksums`,
/// `#version: 2`, `#hash: SHA256`, `#media_type <i>: <type>`, `<i>, <size>, <hex>`).
pub(crate) fn parse_sha256_streams(
    stdout: &[u8],
    expected_count: usize,
    kind: char,
) -> Option<Vec<String>> {
    let text = std::str::from_utf8(stdout).ok()?;
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let first = lines.first()?;
    if !first.starts_with('#') {
        return parse_v1(&lines, expected_count, kind);
    }
    parse_v2(&lines, expected_count, kind)
}

fn parse_v1(lines: &[&str], expected_count: usize, kind: char) -> Option<Vec<String>> {
    if lines.len() != expected_count {
        return None;
    }
    lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let prefix = format!("{index},{kind},SHA256=");
            valid_sha256(line.strip_prefix(&prefix)?)
        })
        .collect()
}

fn parse_v2(lines: &[&str], expected_count: usize, kind: char) -> Option<Vec<String>> {
    let expected_type = match kind {
        'v' => "video",
        'a' => "audio",
        _ => return None,
    };
    let split = lines.iter().position(|line| !line.starts_with('#'))?;
    let (headers, data) = lines.split_at(split);
    if data.iter().any(|line| line.starts_with('#')) {
        return None;
    }
    let has_format = headers.contains(&"#format: stream checksums");
    let has_version = headers.contains(&"#version: 2");
    let has_hash = headers.iter().any(|line| {
        line.strip_prefix("#hash:")
            .is_some_and(|algo| algo.trim().eq_ignore_ascii_case("SHA256"))
    });
    if !has_format || !has_version || !has_hash {
        return None;
    }
    for index in 0..expected_count {
        let marker = format!("#media_type {index}: {expected_type}");
        if !headers.contains(&marker.as_str()) {
            return None;
        }
    }
    if data.len() != expected_count {
        return None;
    }
    data.iter()
        .enumerate()
        .map(|(index, line)| {
            let mut fields = line.split(',').map(str::trim);
            let stream_index = fields.next()?;
            let size = fields.next()?;
            let digest = fields.next()?;
            if fields.next().is_some() {
                return None;
            }
            if stream_index.parse::<usize>().ok()? != index {
                return None;
            }
            if size.parse::<u64>().ok()? == 0 {
                return None;
            }
            valid_sha256(digest)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const H1: &str = "482bf6a734c2b193d4a7e2be4723220954aa8b5024cd694230ee712963d62853";
    const H2: &str = "586d97959878a6e1e4098ee9fb82389ae00cb3c8ef9bef6f4fb2c833faa8456d";

    #[test]
    fn parses_v1_video_and_multi_audio() {
        let v1_video = format!("0,v,SHA256={H1}\n");
        assert_eq!(
            parse_sha256_streams(v1_video.as_bytes(), 1, 'v'),
            Some(vec![H1.to_owned()])
        );
        let v1_audio = format!("0,a,SHA256={H1}\n1,a,SHA256={H2}\n");
        assert_eq!(
            parse_sha256_streams(v1_audio.as_bytes(), 2, 'a'),
            Some(vec![H1.to_owned(), H2.to_owned()])
        );
    }

    #[test]
    fn parses_v2_video_and_multi_audio() {
        let v2_video = format!(
            "#format: stream checksums\n\
             #version: 2\n\
             #hash: SHA256\n\
             #software: Lavf63.16.100\n\
             #tb 0: 1/5\n\
             #media_type 0: video\n\
             #stream#, size, hash\n\
             0,       30720, {H1}\n"
        );
        assert_eq!(
            parse_sha256_streams(v2_video.as_bytes(), 1, 'v'),
            Some(vec![H1.to_owned()])
        );
        let v2_audio = format!(
            "#format: stream checksums\n\
             #version: 2\n\
             #hash: SHA256\n\
             #media_type 0: audio\n\
             #media_type 1: audio\n\
             #stream#, size, hash\n\
             0,      176400, {H1}\n\
             1,      176400, {H2}\n"
        );
        assert_eq!(
            parse_sha256_streams(v2_audio.as_bytes(), 2, 'a'),
            Some(vec![H1.to_owned(), H2.to_owned()])
        );
    }

    #[test]
    fn rejects_empty_zero_size_wrong_type_and_truncated_outputs() {
        let empty_v1 = format!("0,v,SHA256={EMPTY_SHA256}\n");
        assert_eq!(parse_sha256_streams(empty_v1.as_bytes(), 1, 'v'), None);

        let zero_size_v2 = format!(
            "#format: stream checksums\n#version: 2\n#hash: SHA256\n#media_type 0: video\n#stream#, size, hash\n0, 0, {H1}\n"
        );
        assert_eq!(parse_sha256_streams(zero_size_v2.as_bytes(), 1, 'v'), None);

        let wrong_type_v2 = format!(
            "#format: stream checksums\n#version: 2\n#hash: SHA256\n#media_type 0: audio\n#stream#, size, hash\n0, 128, {H1}\n"
        );
        assert_eq!(parse_sha256_streams(wrong_type_v2.as_bytes(), 1, 'v'), None);

        let truncated_v2 = format!(
            "#format: stream checksums\n#version: 2\n#hash: SHA256\n#media_type 0: audio\n#media_type 1: audio\n#stream#, size, hash\n0, 128, {H1}\n"
        );
        assert_eq!(parse_sha256_streams(truncated_v2.as_bytes(), 2, 'a'), None);
    }
}
