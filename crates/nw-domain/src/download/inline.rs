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
    if command == crate::projects::marker_csv::COMMAND {
        let export: crate::projects::marker_csv::Export = crate::commands::parse(result.clone())?;
        export.verify()?;
        return Ok(Some(InlineDocument {
            filename: "markers.csv".into(),
            bytes: export.document.into_bytes(),
            sha256: export.document_sha256,
        }));
    }
    use crate::projects::captions::{EXPORT, EXPORT_VTT, Sidecar};
    if matches!(command, EXPORT | EXPORT_VTT) {
        let sidecar: Sidecar = crate::commands::parse(result.clone())?;
        let filename = if command == EXPORT_VTT {
            sidecar.verify_vtt()?;
            "captions.vtt"
        } else {
            sidecar.verify()?;
            "captions.srt"
        };
        return Ok((sidecar.cue_count != 0).then(|| InlineDocument {
            filename: filename.into(),
            bytes: sidecar.document.into_bytes(),
            sha256: sidecar.document_sha256,
        }));
    }
    if command == crate::contact_sheet::COMMAND {
        let sheet: crate::contact_sheet::Export = crate::commands::parse(result.clone())?;
        return Ok(Some(InlineDocument {
            filename: "contact-sheet.png".into(),
            bytes: sheet.bytes()?,
            sha256: sheet.encoded_sha256,
        }));
    }
    if command == crate::cover_extract::COMMAND {
        let cover: crate::cover_extract::Export = crate::commands::parse(result.clone())?;
        return Ok(Some(InlineDocument {
            filename: cover.format.filename().into(),
            bytes: cover.bytes()?,
            sha256: cover.encoded_sha256,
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
    if command == crate::gif_export::COMMAND {
        use crate::gif_export::{Export, MAX_INLINE_BYTES, MIME_TYPE};
        let export: Export = crate::commands::parse(result.clone())?;
        let bytes = decode_binary_document(&export.gif_base64, MAX_INLINE_BYTES)?;
        let receipt = export.receipt;
        if bytes.len() != receipt.encoded_byte_count
            || receipt.mime_type != MIME_TYPE
            || !bytes.starts_with(b"GIF89a")
            || bytes.last() != Some(&b';')
            || hash(&bytes) != receipt.encoded_sha256
        {
            return Err(DomainError::new(
                "ARTIFACT_CHANGED",
                "Inline GIF differs from its verified receipt",
            ));
        }
        return Ok(Some(InlineDocument {
            filename: "timeline.gif".into(),
            bytes,
            sha256: receipt.encoded_sha256,
        }));
    }
    if command == crate::reports::registered_inventory::COMMAND {
        return inventory_document(None, result).map(Some);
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
    if filename == "frame.png" && !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(invalid("The inline frame is not encoded as PNG"));
    }
    Ok(Some(InlineDocument {
        filename: filename.into(),
        bytes,
        sha256: sha256.into(),
    }))
}

/// Bind client saves to the captured request when its operation has multiple outputs.
pub fn inline_document_for_request(
    request: &crate::commands::Request,
    result: &Value,
) -> Result<Option<InlineDocument>> {
    if request.command.id == crate::reports::registered_inventory::COMMAND {
        return inventory_document(Some(&request.params), result).map(Some);
    }
    if request.command.id == crate::preview::OBSERVE_COMMAND {
        use crate::preview::{ObserveInput, PNG_MIME_TYPE, WAVE_MIME_TYPE};

        let input: ObserveInput = crate::commands::parse(request.params.clone())?;
        let still = matches!(input, ObserveInput::Still { .. });
        let (payload, other, mime) = if still {
            ("png_base64", "audio_base64", PNG_MIME_TYPE)
        } else {
            ("audio_base64", "png_base64", WAVE_MIME_TYPE)
        };
        let mismatch = || {
            DomainError::new(
                "INVALID_RESPONSE",
                "The inline observation differs from the requested media type",
            )
        };
        if !result[payload].is_string()
            || result.get(other).is_some()
            || result["metadata"]["mime_type"] != mime
        {
            return Err(mismatch());
        }
        let document = inline_document(&request.command.id, result)?.ok_or_else(mismatch)?;
        if !still
            && (!document.bytes.starts_with(b"RIFF")
                || document.bytes.get(8..12) != Some(b"WAVE".as_slice()))
        {
            return Err(mismatch());
        }
        return Ok(Some(document));
    }
    inline_document(&request.command.id, result)
}

fn inventory_document(params: Option<&Value>, result: &Value) -> Result<InlineDocument> {
    use crate::reports::registered_inventory::{Format, Input, MAX_DOCUMENT_BYTES, Report};
    let report: Report = crate::commands::parse(result.clone())?;
    if let Some(params) = params {
        let input: Input = crate::commands::parse(params.clone())?;
        if input.asset_id != report.asset_id || input.format != report.format {
            return Err(DomainError::new(
                "INVALID_RESPONSE",
                "The media inventory differs from the requested asset or format",
            ));
        }
    }
    let bytes = report.document.into_bytes();
    if bytes.is_empty()
        || bytes.len() > MAX_DOCUMENT_BYTES
        || hash(&bytes) != report.document_sha256
        || (report.format != Format::Html && bytes.contains(&b'<'))
    {
        return Err(DomainError::new(
            "ARTIFACT_CHANGED",
            "Inline document differs from its bounded media inventory",
        ));
    }
    Ok(InlineDocument {
        filename: report.format.filename().into(),
        bytes,
        sha256: report.document_sha256,
    })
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

    use crate::{
        commands::Request,
        reports::registered_inventory::{COMMAND, MAX_DOCUMENT_BYTES},
    };
    let request = Request::query(COMMAND, json!({"asset_id":"media","format":"text"}));
    let report = json!({
        "asset_id": "media",
        "source_sha256": "registered",
        "origin": "registered_probe",
        "format": "text",
        "document": text,
        "document_sha256": digest,
    });
    let document = inline_document_for_request(&request, &report)
        .unwrap()
        .unwrap();
    assert_eq!(document.filename, "media-inventory.txt");
    assert_eq!(document.bytes, text.as_bytes());
    for params in [
        json!({"asset_id":"other","format":"text"}),
        json!({"asset_id":"media"}),
        json!({"asset_id":"media","format":"json"}),
    ] {
        let mismatched = Request::query(COMMAND, params);
        assert_eq!(
            inline_document_for_request(&mismatched, &report)
                .err()
                .unwrap()
                .code,
            "INVALID_RESPONSE",
        );
    }
    for unsafe_document in ["<img>".into(), "x".repeat(MAX_DOCUMENT_BYTES + 1)] {
        let mut invalid = report.clone();
        invalid["document_sha256"] = json!(hash(unsafe_document.as_bytes()));
        invalid["document"] = json!(unsafe_document);
        assert_eq!(
            inline_document_for_request(&request, &invalid)
                .err()
                .unwrap()
                .code,
            "ARTIFACT_CHANGED",
        );
    }
}

#[cfg(test)]
pub(super) fn observation_saves_keep_the_captured_media_type() {
    use crate::{
        commands::Request,
        media::AudioLayout,
        preview::{
            AudioEncoding, AudioObservationInput, AudioTarget, Delivery, FRAME_EXPORT_COMMAND,
            OBSERVE_COMMAND, ObserveInput, PNG_MIME_TYPE, SampleRange, SourcePolicy,
            WAVE_MIME_TYPE,
        },
    };
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::json;

    let still = ObserveInput::source("source".into(), 0, 0);
    let audio = ObserveInput::Audio(AudioObservationInput {
        target: AudioTarget {
            asset_id: "source".into(),
            stream_index: 1,
        },
        range: SampleRange { start: 0, end: 1 },
        sample_rate: 48_000,
        channel_layout: AudioLayout::Mono,
        source_policy: SourcePolicy::OriginalRequired,
        encoding: AudioEncoding::WavePcm16 {},
        delivery: Delivery::Inline,
    });
    let make_request =
        |input: ObserveInput| Request::query(OBSERVE_COMMAND, serde_json::to_value(input).unwrap());
    let still = make_request(still);
    let audio = make_request(audio);
    let png = b"\x89PNG\r\n\x1a\n";
    let wave = b"RIFF\x04\0\0\0WAVE";
    let result = |field: &str, mime: &str, bytes: &[u8]| {
        json!({
            (field): STANDARD.encode(bytes),
            "metadata": {
                "mime_type": mime,
                "encoded_byte_count": bytes.len(),
                "encoded_sha256": hash(bytes)
            }
        })
    };
    let png_result = result("png_base64", PNG_MIME_TYPE, png);
    let wave_result = result("audio_base64", WAVE_MIME_TYPE, wave);
    for (request, valid, wrong, file, bytes) in [
        (
            &still,
            &png_result,
            &wave_result,
            "frame.png",
            png.as_slice(),
        ),
        (
            &audio,
            &wave_result,
            &png_result,
            "samples.wav",
            wave.as_slice(),
        ),
    ] {
        let document = inline_document_for_request(request, valid)
            .unwrap()
            .unwrap();
        assert_eq!(document.filename, file);
        assert_eq!(document.bytes, bytes);
        assert_eq!(
            inline_document_for_request(request, wrong)
                .err()
                .unwrap()
                .code,
            "INVALID_RESPONSE"
        );
    }
    let mislabeled = result("png_base64", PNG_MIME_TYPE, wave);
    assert!(inline_document_for_request(&still, &mislabeled).is_err());
    let frame = Request::query(FRAME_EXPORT_COMMAND, json!({}));
    let saved = inline_document_for_request(&frame, &png_result)
        .unwrap()
        .unwrap();
    assert_eq!(saved.filename, "frame.png");
    assert_eq!(saved.bytes.as_slice(), png);
    assert_eq!(
        inline_document(FRAME_EXPORT_COMMAND, &mislabeled)
            .err()
            .unwrap()
            .code,
        "INVALID_RESPONSE"
    );
    for (field, change) in [
        ("encoded_byte_count", json!(png.len() + 1)),
        ("encoded_sha256", json!(hash(wave))),
    ] {
        let mut wrong = png_result.clone();
        wrong["metadata"][field] = change;
        assert_eq!(
            inline_document_for_request(&frame, &wrong)
                .err()
                .unwrap()
                .code,
            "ARTIFACT_CHANGED"
        );
    }
    let mut ambiguous = png_result;
    ambiguous["audio_base64"] = wave_result["audio_base64"].clone();
    assert!(inline_document_for_request(&still, &ambiguous).is_err());
}
