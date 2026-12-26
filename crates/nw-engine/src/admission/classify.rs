//! Magic-signature classification for self-contained FFmpeg 9.1 formats.
//!
//! Strictly rejects playlist and external-reference documents (`#EXTM3U`, `ffconcat`, `<MPD>`).
use super::{PNG_SIGNATURE, subrip_prefix};
use nw_domain::{DomainError, Result};

const ASF_GUID: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];

pub(super) fn classify(bytes: &[u8]) -> Result<&'static str> {
    if bytes.starts_with(PNG_SIGNATURE) {
        return Ok("png_pipe");
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok("jpeg_pipe");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Ok("gif");
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 54 {
        return Ok("bmp_pipe");
    }
    if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        return Ok("tiff_pipe");
    }
    if bytes.starts_with(&[0x76, 0x2f, 0x31, 0x01]) {
        return Ok("exr_pipe");
    }
    if matches!(
        bytes.get(..3),
        Some(b"P6\n" | b"P5\n" | b"P4\n" | b"P3\n" | b"P2\n" | b"P1\n")
    ) {
        return Ok("ppm_pipe");
    }
    if bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return Ok("matroska");
    }
    if bytes.starts_with(b"fLaC") {
        return Ok("flac");
    }
    if bytes.starts_with(b"OggS") {
        return Ok("ogg");
    }
    if bytes.starts_with(b"FLV\x01") {
        return Ok("flv");
    }
    if bytes.starts_with(&ASF_GUID) {
        return Ok("asf");
    }
    if bytes.starts_with(&[0x06, 0x0e, 0x2b, 0x34]) {
        return Ok("mxf");
    }
    if bytes.starts_with(b"nut/multimedia container\0") {
        return Ok("nut");
    }
    if bytes.starts_with(b"DKIF") {
        return Ok("ivf");
    }
    if bytes.starts_with(b"YUV4MPEG2 ") {
        return Ok("yuv4mpegpipe");
    }
    if bytes.starts_with(&[0x1f, 0x07, 0x00]) {
        return Ok("dv");
    }
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0xba]) || bytes.starts_with(&[0x00, 0x00, 0x01, 0xb3])
    {
        return Ok("mpeg");
    }
    if bytes.starts_with(b"caff") {
        return Ok("caf");
    }
    if bytes.starts_with(b"wvpk") {
        return Ok("wv");
    }
    if bytes.starts_with(&[0x0b, 0x77]) {
        return Ok("ac3");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"FORM" && matches!(&bytes[8..12], b"AIFF" | b"AIFC") {
        return Ok("aiff");
    }
    if bytes.len() >= 12 && matches!(&bytes[..4], b"RIFF" | b"RF64") {
        match &bytes[8..12] {
            b"WAVE" => return Ok("wav"),
            b"AVI " if bytes.starts_with(b"RIFF") => return Ok("avi"),
            b"WEBP" if bytes.starts_with(b"RIFF") => return Ok("webp_pipe"),
            _ => {}
        }
    }
    if bytes.len() >= 8
        && matches!(
            &bytes[4..8],
            b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip"
        )
    {
        return Ok("mov");
    }
    if bytes.starts_with(b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xff && bytes[1] & 0xe6 == 0xe2)
    {
        return Ok("mp3");
    }
    if bytes.len() >= 2 && bytes[0] == 0xff && bytes[1] & 0xf6 == 0xf0 {
        return Ok("aac");
    }
    if (bytes.len() >= 189 && bytes[0] == 0x47 && bytes[188] == 0x47)
        || (bytes.len() >= 197 && bytes[4] == 0x47 && bytes[196] == 0x47)
    {
        return Ok("mpegts");
    }
    let trimmed = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if trimmed.starts_with(b"WEBVTT") {
        return Ok("webvtt");
    }
    if trimmed.starts_with(b"[Script Info]") {
        return Ok("ass");
    }
    if subrip_prefix(bytes) {
        return Ok("srt");
    }
    Err(DomainError::new(
        "INPUT_ROUTE_REQUIRED",
        "No ordinary self-contained file route matches this content; reference manifests and sequences require an explicit resolver",
    ))
}

pub fn frozen_demuxer(format: &str) -> Result<&'static str> {
    match format {
        "matroska,webm" | "matroska" | "webm" => Ok("matroska"),
        "mov,mp4,m4a,3gp,3g2,mj2" | "mov" | "mp4" | "m4a" | "avif" => Ok("mov"),
        "avi" => Ok("avi"),
        "mpegts" => Ok("mpegts"),
        "mpeg" | "mpegvideo" => Ok("mpeg"),
        "flv" => Ok("flv"),
        "asf" => Ok("asf"),
        "mxf" => Ok("mxf"),
        "nut" => Ok("nut"),
        "ivf" => Ok("ivf"),
        "yuv4mpegpipe" => Ok("yuv4mpegpipe"),
        "dv" => Ok("dv"),
        "wav" => Ok("wav"),
        "flac" => Ok("flac"),
        "mp3" => Ok("mp3"),
        "aac" => Ok("aac"),
        "aiff" => Ok("aiff"),
        "ac3" | "eac3" => Ok("ac3"),
        "caf" => Ok("caf"),
        "wv" => Ok("wv"),
        "ogg" => Ok("ogg"),
        "srt" => Ok("srt"),
        "webvtt" => Ok("webvtt"),
        "ass" | "ssa" => Ok("ass"),
        "png_pipe" => Ok("png_pipe"),
        "jpeg_pipe" => Ok("jpeg_pipe"),
        "gif" => Ok("gif"),
        "webp_pipe" => Ok("webp_pipe"),
        "bmp_pipe" => Ok("bmp_pipe"),
        "tiff_pipe" => Ok("tiff_pipe"),
        "exr_pipe" => Ok("exr_pipe"),
        "ppm_pipe" | "pgm_pipe" | "pbm_pipe" => Ok("ppm_pipe"),
        _ => Err(DomainError::new(
            "INPUT_ROUTE_REQUIRED",
            "The frozen probe has no admitted ordinary demuxer",
        )),
    }
}

pub(crate) fn still_codec(demuxer: &str) -> Option<&'static str> {
    match demuxer {
        "png_pipe" => Some("png"),
        "jpeg_pipe" => Some("mjpeg"),
        "webp_pipe" => Some("webp"),
        "bmp_pipe" => Some("bmp"),
        "tiff_pipe" => Some("tiff"),
        "exr_pipe" => Some("exr"),
        "ppm_pipe" => Some("ppm"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_broad_ffmpeg_formats_and_rejects_playlists() {
        assert_eq!(
            classify(&[0x1A, 0x45, 0xDF, 0xA3, 0x00, 0x00, 0x00, 0x00]).unwrap(),
            "matroska"
        );
        assert_eq!(classify(b"\x00\x00\x00\x18ftypisom").unwrap(), "mov");
        assert_eq!(classify(b"RIFF\x24\x00\x00\x00AVI ").unwrap(), "avi");
        assert_eq!(classify(b"RIFF\x24\x00\x00\x00WAVE").unwrap(), "wav");
        assert_eq!(classify(b"fLaC\x00\x00\x00\x22").unwrap(), "flac");
        assert_eq!(classify(b"OggS\x00\x02\x00\x00").unwrap(), "ogg");
        assert_eq!(classify(b"ID3\x04\x00\x00").unwrap(), "mp3");
        assert_eq!(classify(b"FLV\x01\x05\x00\x00\x00\x09").unwrap(), "flv");
        assert_eq!(
            classify(b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0d").unwrap(),
            "png_pipe"
        );
        assert_eq!(
            classify(&[0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10]).unwrap(),
            "jpeg_pipe"
        );
        assert_eq!(classify(b"RIFF\x24\x00\x00\x00WEBP").unwrap(), "webp_pipe");
        assert_eq!(classify(b"GIF89a\x01\x00").unwrap(), "gif");
        let mut bmp = [0u8; 54];
        bmp[..2].copy_from_slice(b"BM");
        assert_eq!(classify(&bmp).unwrap(), "bmp_pipe");
        assert_eq!(classify(b"II*\x00\x08\x00\x00\x00").unwrap(), "tiff_pipe");
        assert_eq!(
            classify(b"\x76\x2F\x31\x01\x02\x00\x00\x00").unwrap(),
            "exr_pipe"
        );
        assert_eq!(
            classify(b"1\n00:00:00,000 --> 00:00:01,000\nHi\n").unwrap(),
            "srt"
        );
        assert_eq!(
            classify(b"WEBVTT\n\n00:00.000 --> 00:01.000\nHi\n").unwrap(),
            "webvtt"
        );
        assert_eq!(classify(b"[Script Info]\nTitle: test\n").unwrap(), "ass");
        assert_eq!(
            classify(b"#EXTM3U\n#EXT-X-VERSION:3\n").unwrap_err().code,
            "INPUT_ROUTE_REQUIRED"
        );
        assert_eq!(
            classify(b"ffconcat version 1.0\nfile a.mp4\n")
                .unwrap_err()
                .code,
            "INPUT_ROUTE_REQUIRED"
        );
        assert_eq!(
            classify(b"<MPD xmlns=\"urn:mpeg:dash\">\n")
                .unwrap_err()
                .code,
            "INPUT_ROUTE_REQUIRED"
        );
        assert_eq!(still_codec("png_pipe"), Some("png"));
        assert_eq!(still_codec("jpeg_pipe"), Some("mjpeg"));
        assert_eq!(still_codec("webp_pipe"), Some("webp"));
        assert_eq!(still_codec("matroska"), None);
    }

    #[test]
    fn frozen_demuxer_maps_expected_admitted_names() {
        for (raw, want) in [
            ("matroska,webm", "matroska"),
            ("mov,mp4,m4a,3gp,3g2,mj2", "mov"),
            ("flac", "flac"),
            ("mpegts", "mpegts"),
            ("srt", "srt"),
            ("webvtt", "webvtt"),
            ("ass", "ass"),
        ] {
            assert_eq!(frozen_demuxer(raw).unwrap(), want);
        }
        assert!(frozen_demuxer("hls").is_err());
        assert!(frozen_demuxer("dash").is_err());
        assert!(frozen_demuxer("concat").is_err());
    }
}
