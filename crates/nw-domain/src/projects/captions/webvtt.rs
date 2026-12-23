//! Encode and verify the plain-text subset exported from committed captions.
use super::*;

const HEADER: &str = "WEBVTT\n\n";
const MAX_WEBVTT_BYTES: usize = 64 * 1024;

impl CaptionTrack {
    pub fn webvtt_document(&self) -> Result<String> {
        self.validate()?;
        let mut document = String::from(HEADER);
        let clock = |ms| format_clock(ms).replace(',', ".");
        for cue in &self.cues {
            let start = clock(cue.start_ms);
            let end = clock(cue.end_ms);
            // Match the donor's literal-text escaping before inserting the payload.
            let text = cue
                .text
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            write!(document, "{start} --> {end}\n{text}\n\n")
                .map_err(|_| invalid("Could not format WebVTT cue"))?;
            if document.len() > MAX_WEBVTT_BYTES {
                return Err(limit("Canonical WebVTT document exceeds 64 KiB"));
            }
        }
        Ok(document)
    }
}

impl Sidecar {
    pub fn from_vtt_track(
        project_id: ProjectId,
        input: ExportInput,
        track: &CaptionTrack,
    ) -> Result<Self> {
        Ok(Self::from_document(
            project_id,
            input,
            track,
            track.webvtt_document()?,
        ))
    }

    pub fn verify_vtt(&self) -> Result<()> {
        let changed = || DomainError::new("ARTIFACT_CHANGED", "WebVTT sidecar differs");
        let track = parse_document(&self.language, &self.document).map_err(|_| changed())?;
        if track.cues.len() != self.cue_count
            || track.webvtt_document().map_err(|_| changed())? != self.document
            || hash(self.document.as_bytes()) != self.document_sha256
        {
            return Err(changed());
        }
        Ok(())
    }
}

fn parse_document(language: &str, document: &str) -> Result<CaptionTrack> {
    if document.len() > MAX_WEBVTT_BYTES {
        return Err(limit("Canonical WebVTT document exceeds 64 KiB"));
    }
    let malformed = || invalid("Expected the canonical WebVTT cue format");
    let body = document.strip_prefix(HEADER).ok_or_else(malformed)?;
    let mut cues = Vec::new();
    if !body.is_empty() {
        let body = body.strip_suffix("\n\n").ok_or_else(malformed)?;
        for block in body.split("\n\n") {
            if cues.len() >= MAX_CUES {
                return Err(limit("Caption track exceeds 128 cues"));
            }
            let (range, text) = block.split_once('\n').ok_or_else(malformed)?;
            let (start, end) = range.split_once(" --> ").ok_or_else(malformed)?;
            let clock = |value: &str| parse_clock(&value.replace('.', ","));
            cues.push(Cue {
                start_ms: clock(start)?,
                end_ms: clock(end)?,
                text: text
                    .replace("&gt;", ">")
                    .replace("&lt;", "<")
                    .replace("&amp;", "&"),
            });
        }
    }
    Ok(CaptionTrack {
        language: language.into(),
        cues,
    })
}
