//! Verify inline owner results and prepare them for local file delivery.
use crate::{
    DomainError, Result,
    commands::MAX_RESULT_BYTES,
    interchange::{MAX_BINARY_BYTES, decode_binary_document},
    projects::hash,
};
use serde_json::Value;

#[derive(Clone)]
pub struct InlineDocument {
    pub filename: String,
    pub bytes: Vec<u8>,
    pub sha256: String,
}

pub fn inline_document(command: &str, result: &Value) -> Result<Option<InlineDocument>> {
    if command == crate::projects::captions::EXPORT {
        let sidecar: crate::projects::captions::Sidecar = crate::commands::parse(result.clone())?;
        sidecar.verify()?;
        return Ok((sidecar.cue_count != 0).then(|| InlineDocument {
            filename: "captions.srt".into(),
            bytes: sidecar.document.into_bytes(),
            sha256: sidecar.document_sha256,
        }));
    }
    if command == crate::scopes::COMMAND {
        let scope: crate::scopes::ScopeResult = crate::commands::parse(result.clone())?;
        let rgba = scope.verified_rgba()?;
        let mut bytes = format!(
            "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
            scope.width, scope.height
        )
        .into_bytes();
        bytes.extend(rgba);
        return Ok(Some(InlineDocument {
            filename: "signal-scope.pam".into(),
            sha256: hash(&bytes),
            bytes,
        }));
    }
    let filename = match command {
        "interchange.edl.export" => "timeline.edl",
        "interchange.otio.export" => "timeline.otio",
        "interchange.fcp7.export" => "timeline.xml",
        "interchange.fcpxml.export" => "timeline.fcpxml",
        "interchange.aaf.export" => "timeline.aaf",
        "interchange.omf.export" => "timeline.omf",
        "interchange.ale.export" => "media.ale",
        "chapters.export" => "chapters.ffmetadata",
        crate::preview::FRAME_EXPORT_COMMAND => "frame.png",
        crate::preview::OBSERVE_COMMAND if result.get("png_base64").is_some() => "frame.png",
        crate::preview::OBSERVE_COMMAND => "samples.wav",
        _ => return Ok(None),
    };
    let (key, sha256, binary_limit) = match filename {
        "timeline.aaf" | "timeline.omf" => (
            "document_base64",
            &result["document_sha256"],
            Some(MAX_BINARY_BYTES),
        ),
        "chapters.ffmetadata" => ("ffmetadata", &result["sha256"], None),
        "frame.png" => (
            "png_base64",
            &result["metadata"]["encoded_sha256"],
            Some(MAX_RESULT_BYTES),
        ),
        "samples.wav" => (
            "audio_base64",
            &result["metadata"]["encoded_sha256"],
            Some(MAX_RESULT_BYTES),
        ),
        _ => ("document", &result["document_sha256"], None),
    };
    let invalid = |message| DomainError::new("INVALID_RESPONSE", message);
    let sha256 = sha256
        .as_str()
        .ok_or_else(|| invalid("Inline result has no SHA-256"))?;
    let value = result[key]
        .as_str()
        .ok_or_else(|| invalid("Inline result has no file data"))?;
    let bytes = if let Some(limit) = binary_limit {
        decode_binary_document(value, limit)?
    } else {
        value.as_bytes().to_vec()
    };
    let observation = matches!(
        command,
        crate::preview::OBSERVE_COMMAND | crate::preview::FRAME_EXPORT_COMMAND
    );
    if bytes.is_empty()
        || bytes.len() > MAX_RESULT_BYTES
        || hash(&bytes) != sha256
        || (observation
            && result["metadata"]["encoded_byte_count"].as_u64() != Some(bytes.len() as u64))
    {
        return Err(DomainError::new(
            "ARTIFACT_CHANGED",
            "Inline result does not match its byte count or SHA-256",
        ));
    }
    Ok(Some(InlineDocument {
        filename: filename.into(),
        bytes,
        sha256: sha256.into(),
    }))
}

#[cfg(test)]
pub(super) fn inline_exports_preserve_utf8_bytes_and_reject_changed_digests() {
    use serde_json::json;

    let text = "TITLE: تدوین\n";
    let digest = hash(text.as_bytes());
    let mut result = json!({"document": text, "document_sha256": digest});
    let saved = inline_document("interchange.edl.export", &result)
        .unwrap()
        .unwrap();
    assert_eq!(saved.filename, "timeline.edl");
    assert_eq!(saved.bytes.as_slice(), text.as_bytes());
    result["document"] = json!("TITLE: changed\n");
    assert!(inline_document("interchange.edl.export", &result).is_err());
}
