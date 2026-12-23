//! Sample-domain cuts, ordered edits and pitch-preserving tempo changes.
use crate::{
    DomainError, Result,
    mux::{Stream, StreamKind},
    records::MediaProbe,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

const MAX_OUTPUT_BYTES: u64 = 512 * 1024 * 1024;
const MAX_REVERSE_BYTES: u64 = 64 * 1024 * 1024;

pub fn original_s16_flac(probe: &MediaProbe, stream: &Stream) -> bool {
    matches!(probe.format.as_str(), "flac" | "matroska" | "matroska,webm")
        && stream.kind == StreamKind::Audio
        && stream.codec == "flac"
        && !stream.attached_picture()
        && probe
            .stream_details
            .get(&stream.index)
            .is_some_and(|details| {
                details["sample_fmt"] == "s16"
                    && details["bits_per_raw_sample"] == "16"
                    && matches!(
                        (
                            details["channels"].as_u64(),
                            details["channel_layout"].as_str()
                        ),
                        (Some(1), Some("mono"))
                            | (Some(2), Some("stereo"))
                            | (Some(6), Some("5.1"))
                    )
                    && details["sample_rate"]
                        .as_str()
                        .and_then(|value| value.parse::<u32>().ok())
                        .is_some_and(|rate| (8000..=192000).contains(&rate))
            })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditInput {
    pub asset_id: String,
    pub output: String,
    pub stream_index: u32,
    #[schemars(length(min = 1, max = 16))]
    pub pieces: Vec<Piece>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    pub start_sample: u32,
    pub end_sample: u32,
    pub reverse: bool,
    #[schemars(range(min = 10, max = 800))]
    pub tempo_hundredths: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub stream_index: u32,
    pub source_samples: u32,
    pub sample_rate: u32,
    pub channel_layout: String,
    pub channels: u8,
    pub pieces: Vec<Piece>,
}

impl Edit {
    pub fn output_samples(&self) -> Result<(u64, u64)> {
        if !(1..=16).contains(&self.pieces.len())
            || !(8000..=192000).contains(&self.sample_rate)
            || !matches!(
                (self.channels, self.channel_layout.as_str()),
                (1, "mono") | (2, "stereo") | (6, "5.1" | "5.1(side)")
            )
        {
            return Err(invalid(
                "Select one to sixteen pieces and an admitted PCM channel layout and sample rate",
            ));
        }
        let mut nominal = 0u64;
        let mut tolerance = 0u64;
        let mut reverse_bytes = 0u64;
        let frame_bytes = u64::from(self.channels) * 2;
        for piece in &self.pieces {
            if piece.start_sample >= piece.end_sample
                || piece.end_sample > self.source_samples
                || !(10..=800).contains(&piece.tempo_hundredths)
            {
                return Err(invalid(
                    "Each positive sample interval must fit the verified source and use a tempo from 0.10× to 8×",
                ));
            }
            let length = u64::from(piece.end_sample - piece.start_sample);
            let tempo = u64::from(piece.tempo_hundredths);
            nominal += (length * 100 + tempo / 2) / tempo;
            if piece.reverse {
                reverse_bytes += length * frame_bytes;
            }
            if tempo != 100 {
                if length < u64::from(self.sample_rate) {
                    return Err(invalid(
                        "Tempo changes require at least one second of original audio per piece",
                    ));
                }
                // FFmpeg's overlap-add filter window can change the exact sample
                // count. Review and verify a bounded deviation rather than pad silently.
                tolerance += u64::from(self.sample_rate) / 20 + length * 2 / tempo;
            }
        }
        if reverse_bytes > MAX_REVERSE_BYTES
            || nominal.saturating_add(tolerance) * frame_bytes > MAX_OUTPUT_BYTES
        {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "The selected audio exceeds the reverse memory or output size budget",
            ));
        }
        Ok((nominal, tolerance))
    }
}

fn invalid(message: &str) -> DomainError {
    DomainError::new("VALIDATION_ERROR", message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::{BTreeMap, BTreeSet};

    fn sample_stream(index: u32, kind: StreamKind, codec: &str, attached_pic: bool) -> Stream {
        let mut dispositions = BTreeSet::new();
        if attached_pic {
            dispositions.insert("attached_pic".into());
        }
        Stream {
            index,
            kind,
            codec: codec.into(),
            tags: BTreeMap::new(),
            dispositions,
        }
    }

    fn flac_probe(format: &str, stream_index: u32, details: serde_json::Value) -> MediaProbe {
        let mut stream_details = BTreeMap::new();
        stream_details.insert(stream_index, details);
        MediaProbe {
            probe_timeout: None,
            streams: vec![],
            stream_details,
            format: format.into(),
            container_duration: None,
            global_tags: BTreeMap::new(),
            chapters: json!([]),
            verification_scope: "audio_edit unit test".into(),
        }
    }

    #[test]
    fn original_s16_flac_admits_valid_layouts_and_containers() {
        for (format, channels, layout, rate) in [
            ("flac", 1, "mono", "8000"),
            ("matroska", 2, "stereo", "48000"),
            ("matroska,webm", 6, "5.1", "192000"),
        ] {
            let stream = sample_stream(1, StreamKind::Audio, "flac", false);
            let probe = flac_probe(
                format,
                1,
                json!({
                    "sample_fmt": "s16",
                    "bits_per_raw_sample": "16",
                    "channels": channels,
                    "channel_layout": layout,
                    "sample_rate": rate,
                }),
            );
            assert!(original_s16_flac(&probe, &stream));
        }
    }

    #[test]
    fn original_s16_flac_rejects_disallowed_variants() {
        let valid_details = json!({
            "sample_fmt": "s16",
            "bits_per_raw_sample": "16",
            "channels": 2,
            "channel_layout": "stereo",
            "sample_rate": "48000",
        });
        let audio_flac = sample_stream(0, StreamKind::Audio, "flac", false);

        assert!(!original_s16_flac(
            &flac_probe("mov,mp4,m4a,3gp,3g2,mj2", 0, valid_details.clone()),
            &audio_flac
        ));
        assert!(!original_s16_flac(
            &flac_probe("flac", 0, valid_details.clone()),
            &sample_stream(0, StreamKind::Video, "flac", false)
        ));
        assert!(!original_s16_flac(
            &flac_probe("flac", 0, valid_details.clone()),
            &sample_stream(0, StreamKind::Audio, "opus", false)
        ));
        assert!(!original_s16_flac(
            &flac_probe("flac", 0, valid_details.clone()),
            &sample_stream(0, StreamKind::Video, "flac", true)
        ));

        for bad in [
            json!({"sample_fmt": "s32", "bits_per_raw_sample": "16", "channels": 2, "channel_layout": "stereo", "sample_rate": "48000"}),
            json!({"sample_fmt": "s16", "bits_per_raw_sample": "24", "channels": 2, "channel_layout": "stereo", "sample_rate": "48000"}),
            json!({"sample_fmt": "s16", "bits_per_raw_sample": "16", "channels": 4, "channel_layout": "quad", "sample_rate": "48000"}),
            json!({"sample_fmt": "s16", "bits_per_raw_sample": "16", "channels": 2, "channel_layout": "mono", "sample_rate": "48000"}),
            json!({"sample_fmt": "s16", "bits_per_raw_sample": "16", "channels": 2, "channel_layout": "stereo", "sample_rate": "4000"}),
            json!({"sample_fmt": "s16", "bits_per_raw_sample": "16", "channels": 2, "channel_layout": "stereo", "sample_rate": "384000"}),
            json!({"sample_fmt": "s16", "bits_per_raw_sample": "16", "channels": 2, "channel_layout": "stereo", "sample_rate": "bad"}),
        ] {
            assert!(!original_s16_flac(&flac_probe("flac", 0, bad), &audio_flac));
        }

        // Missing stream details entry
        assert!(!original_s16_flac(
            &flac_probe("flac", 9, valid_details),
            &audio_flac
        ));
    }

    #[test]
    fn output_samples_calculates_nominal_and_tempo_tolerance() {
        let unity = Edit {
            stream_index: 0,
            source_samples: 48_000,
            sample_rate: 48_000,
            channel_layout: "stereo".into(),
            channels: 2,
            pieces: vec![Piece {
                start_sample: 0,
                end_sample: 24_000,
                reverse: true,
                tempo_hundredths: 100,
            }],
        };
        assert_eq!(unity.output_samples().unwrap(), (24_000, 0));

        let retimed = Edit {
            stream_index: 0,
            source_samples: 200_000,
            sample_rate: 48_000,
            channel_layout: "5.1(side)".into(),
            channels: 6,
            pieces: vec![
                Piece {
                    start_sample: 0,
                    end_sample: 96_000,
                    reverse: false,
                    tempo_hundredths: 200,
                },
                Piece {
                    start_sample: 96_000,
                    end_sample: 144_000,
                    reverse: false,
                    tempo_hundredths: 100,
                },
            ],
        };
        // First piece: nominal 48000, tolerance 48000/20 + 96000*2/200 = 2400 + 960 = 3360
        // Second piece: nominal 48000, tolerance 0
        assert_eq!(retimed.output_samples().unwrap(), (96_000, 3_360));
    }

    #[test]
    fn output_samples_validates_bounds_and_budgets() {
        let base = Edit {
            stream_index: 0,
            source_samples: 96_000,
            sample_rate: 48_000,
            channel_layout: "mono".into(),
            channels: 1,
            pieces: vec![Piece {
                start_sample: 0,
                end_sample: 48_000,
                reverse: false,
                tempo_hundredths: 100,
            }],
        };

        // Empty pieces
        let mut e = base.clone();
        e.pieces.clear();
        assert_eq!(e.output_samples().unwrap_err().code, "VALIDATION_ERROR");

        // Too many pieces
        let mut e = base.clone();
        e.pieces = vec![e.pieces[0]; 17];
        assert_eq!(e.output_samples().unwrap_err().code, "VALIDATION_ERROR");

        // Bad sample rate / layout mismatch
        let mut e = base.clone();
        e.sample_rate = 7_999;
        assert_eq!(e.output_samples().unwrap_err().code, "VALIDATION_ERROR");
        let mut e = base.clone();
        e.channel_layout = "stereo".into();
        assert_eq!(e.output_samples().unwrap_err().code, "VALIDATION_ERROR");

        // Invalid interval / exceeds source / tempo range
        for bad_piece in [
            Piece {
                start_sample: 100,
                end_sample: 100,
                reverse: false,
                tempo_hundredths: 100,
            },
            Piece {
                start_sample: 0,
                end_sample: 96_001,
                reverse: false,
                tempo_hundredths: 100,
            },
            Piece {
                start_sample: 0,
                end_sample: 48_000,
                reverse: false,
                tempo_hundredths: 9,
            },
            Piece {
                start_sample: 0,
                end_sample: 48_000,
                reverse: false,
                tempo_hundredths: 801,
            },
            // Tempo change shorter than one second
            Piece {
                start_sample: 0,
                end_sample: 47_999,
                reverse: false,
                tempo_hundredths: 150,
            },
        ] {
            let mut e = base.clone();
            e.pieces = vec![bad_piece];
            assert_eq!(e.output_samples().unwrap_err().code, "VALIDATION_ERROR");
        }

        // Reverse memory budget exceeded (64 MiB + 12 bytes)
        let reverse_overflow = Edit {
            stream_index: 0,
            source_samples: 6_000_000,
            sample_rate: 48_000,
            channel_layout: "5.1".into(),
            channels: 6,
            pieces: vec![Piece {
                start_sample: 0,
                end_sample: 5_592_406,
                reverse: true,
                tempo_hundredths: 100,
            }],
        };
        assert_eq!(
            reverse_overflow.output_samples().unwrap_err().code,
            "RESOURCE_LIMIT"
        );

        // Output size budget exceeded via 0.10x tempo expansion
        let output_overflow = Edit {
            stream_index: 0,
            source_samples: 10_000_000,
            sample_rate: 48_000,
            channel_layout: "5.1".into(),
            channels: 6,
            pieces: vec![Piece {
                start_sample: 0,
                end_sample: 4_500_000,
                reverse: false,
                tempo_hundredths: 10,
            }],
        };
        assert_eq!(
            output_overflow.output_samples().unwrap_err().code,
            "RESOURCE_LIMIT"
        );
    }
}
