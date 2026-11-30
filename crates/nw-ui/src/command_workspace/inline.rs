//! Decode inline owner results without changing their recorded file identity.
use crate::client::InlineDocument;
use nw_domain::{commands::MAX_RESULT_BYTES, interchange::decode_binary_document, projects::hash};
use serde_json::Value;

pub(super) fn document(command: &str, result: &Value) -> Result<Option<InlineDocument>, String> {
    let filename = match command {
        "interchange.edl.export" => "timeline.edl",
        "interchange.otio.export" => "timeline.otio",
        "interchange.fcp7.export" => "timeline.xml",
        "interchange.fcpxml.export" => "timeline.fcpxml",
        "interchange.aaf.export" => "timeline.aaf",
        "interchange.omf.export" => "timeline.omf",
        "interchange.ale.export" => "media.ale",
        "chapters.export" => "chapters.ffmetadata",
        nw_domain::preview::OBSERVE_COMMAND if result.get("png_base64").is_some() => "frame.png",
        nw_domain::preview::OBSERVE_COMMAND => "samples.wav",
        _ => return Ok(None),
    };
    let (key, sha256, binary) = match filename {
        "timeline.aaf" | "timeline.omf" => ("document_base64", &result["document_sha256"], true),
        "chapters.ffmetadata" => ("ffmetadata", &result["sha256"], false),
        "frame.png" => ("png_base64", &result["metadata"]["encoded_sha256"], true),
        "samples.wav" => ("audio_base64", &result["metadata"]["encoded_sha256"], true),
        _ => ("document", &result["document_sha256"], false),
    };
    let sha256 = sha256.as_str().ok_or("Inline result has no SHA-256")?;
    let value = result[key]
        .as_str()
        .ok_or("Inline result has no file data")?;
    let bytes = if binary {
        decode_binary_document(value, MAX_RESULT_BYTES).map_err(|error| error.message)?
    } else {
        value.as_bytes().to_vec()
    };
    let observation = command == nw_domain::preview::OBSERVE_COMMAND;
    if bytes.is_empty()
        || bytes.len() > MAX_RESULT_BYTES
        || hash(&bytes) != sha256
        || (observation
            && result["metadata"]["encoded_byte_count"].as_u64() != Some(bytes.len() as u64))
    {
        return Err("Inline result does not match its byte count or SHA-256".into());
    }
    Ok(Some(InlineDocument {
        filename: filename.into(),
        bytes,
        sha256: sha256.into(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inline_exports_preserve_utf8_bytes_and_reject_changed_digests() {
        let text = "TITLE: تدوین\n";
        let digest = hash(text.as_bytes());
        let mut result = json!({"document": text, "document_sha256": digest});
        let saved = document("interchange.edl.export", &result)
            .unwrap()
            .unwrap();
        assert_eq!(saved.filename, "timeline.edl");
        assert_eq!(saved.bytes.as_slice(), text.as_bytes());
        result["document"] = json!("TITLE: changed\n");
        assert!(document("interchange.edl.export", &result).is_err());
    }
}
