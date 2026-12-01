//! Project one saved SubRip track onto the exact Matroska output clock.
use super::*;
use projects::captions::{CaptionTrack, Cue, parse_srt};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CaptionMux {
    Subrip,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MuxedCaptions {
    pub source_language: String,
    pub matroska_language: String,
    pub cue_count: usize,
    pub document: String,
}

impl MuxedCaptions {
    pub fn from_track(track: &CaptionTrack, range: TimeRange) -> Result<Self> {
        track.document()?;
        let (start, end) = exact_range(range)?;
        let mut cues = Vec::new();
        for cue in &track.cues {
            let first = u64::from(cue.start_ms).max(start);
            let last = u64::from(cue.end_ms).min(end);
            if first < last {
                cues.push(Cue {
                    start_ms: u32::try_from(first - start)
                        .map_err(|_| invalid("Caption output start exceeds the SubRip clock"))?,
                    end_ms: u32::try_from(last - start)
                        .map_err(|_| invalid("Caption output end exceeds the SubRip clock"))?,
                    text: cue.text.clone(),
                });
            }
        }
        let projected = CaptionTrack {
            language: track.language.clone(),
            cues,
        };
        if projected.cues.is_empty() {
            return Err(invalid(
                "No saved caption cue overlaps the selected render range",
            ));
        }
        let output = Self {
            source_language: track.language.clone(),
            matroska_language: matroska_language(&track.language)?.into(),
            cue_count: projected.cues.len(),
            document: projected.document()?,
        };
        output.validate(range)?;
        Ok(output)
    }

    pub(super) fn validate(&self, range: TimeRange) -> Result<()> {
        let (start, end) = exact_range(range)?;
        let captions = parse_srt(&self.source_language, &self.document)?;
        let mut seen = BTreeSet::new();
        if captions
            .cues
            .iter()
            .any(|cue| !seen.insert((cue.start_ms, cue.end_ms, cue.text.as_str())))
        {
            return Err(invalid(
                "Muxed SubRip cannot preserve identical cues at the same output interval",
            ));
        }
        if self.cue_count == 0
            || self.cue_count != captions.cues.len()
            || self.matroska_language != matroska_language(&self.source_language)?
            || captions.document()? != self.document
            || captions
                .cues
                .iter()
                .any(|cue| u64::from(cue.end_ms) > end - start)
        {
            return Err(invalid(
                "Muxed SubRip requires canonical cues inside the reviewed output range",
            ));
        }
        Ok(())
    }
}

fn exact_range(range: TimeRange) -> Result<(u64, u64)> {
    range.validate()?;
    let milliseconds = Rational::new(1000, 1)?;
    let tick = |time| {
        projects::grid_tick(time, milliseconds)
            .map_err(|_| invalid("Muxed SubRip requires whole-millisecond render range boundaries"))
    };
    Ok((tick(range.start)?, tick(range.end)?))
}

fn matroska_language(language: &str) -> Result<&'static str> {
    let primary = language
        .split('-')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    Ok(match primary.as_str() {
        "und" => "und",
        "ar" | "ara" => "ara",
        "de" | "deu" | "ger" => "ger",
        "en" | "eng" => "eng",
        "es" | "spa" => "spa",
        "fa" | "fas" | "per" => "per",
        "fr" | "fra" | "fre" => "fre",
        "it" | "ita" => "ita",
        "ja" | "jpn" => "jpn",
        "ko" | "kor" => "kor",
        "pt" | "por" => "por",
        "ru" | "rus" => "rus",
        "tr" | "tur" => "tur",
        "zh" | "zho" | "chi" => "chi",
        _ => {
            return Err(invalid(
                "Caption language has no admitted Matroska language mapping",
            ));
        }
    })
}
