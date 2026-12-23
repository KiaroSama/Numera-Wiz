//! Write the declared inventory to bounded text and JSON documents.
use super::{MAX_DOCUMENT_BYTES, Origin, report_limit};
use crate::{DomainError, Result, mux::Stream, records::Asset, time::Rational};
use serde::{Serialize, Serializer as _};
use std::{
    collections::BTreeMap,
    io::{self, Write},
};

#[derive(Serialize)]
struct Inventory<'a> {
    schema_version: u8,
    origin: Origin,
    asset_id: &'a str,
    display_name: &'a str,
    source_sha256: &'a str,
    container: &'a str,
    declared_duration: Option<Rational>,
    global_tags: &'a BTreeMap<String, String>,
    streams: &'a [Stream],
}

pub(super) fn render(asset: &Asset, json: bool) -> Result<String> {
    let inventory = Inventory {
        schema_version: 1,
        origin: Origin::RegisteredProbe,
        asset_id: &asset.id,
        display_name: &asset.display_name,
        source_sha256: &asset.identity.sha256,
        container: &asset.probe.format,
        declared_duration: asset.probe.container_duration,
        global_tags: &asset.probe.global_tags,
        streams: &asset.probe.streams,
    };
    let mut output = Document(Vec::new());
    if json {
        serde_json::to_writer_pretty(&mut output, &inventory).map_err(|error| {
            if error.is_io() {
                report_limit()
            } else {
                DomainError::new(
                    "SERIALIZATION_FAILED",
                    "Could not encode the media inventory",
                )
            }
        })?;
        output.write_all(b"\n").map_err(|_| report_limit())?;
    } else {
        inventory.text(&mut output).map_err(|_| report_limit())?;
    }
    String::from_utf8(output.0)
        .map_err(|_| DomainError::new("SERIALIZATION_FAILED", "Media inventory must be UTF-8"))
}

impl Inventory<'_> {
    fn text(&self, output: &mut Document) -> io::Result<()> {
        writeln!(output, "Media inventory")?;
        writeln!(output, "Declared fields from the registered probe.\n")?;
        output.field("Asset", self.display_name)?;
        output.field("Asset ID", self.asset_id)?;
        output.field("Registered SHA-256", self.source_sha256)?;
        output.field("Container", self.container)?;
        if let Some(duration) = self.declared_duration {
            writeln!(
                output,
                "Declared container duration (seconds): {}/{}",
                duration.numerator(),
                duration.denominator()
            )?;
        }
        if !self.global_tags.is_empty() {
            writeln!(output, "\nContainer tags")?;
            for (name, value) in self.global_tags {
                output.tag(name, value)?;
            }
        }
        for stream in self.streams {
            writeln!(output, "\nOriginal stream {}", stream.index)?;
            writeln!(output, "Kind: {:?}", stream.kind)?;
            output.field("Codec", &stream.codec)?;
            for (name, value) in &stream.tags {
                output.tag(name, value)?;
            }
            for disposition in &stream.dispositions {
                output.field("Disposition", disposition)?;
            }
        }
        Ok(())
    }
}

struct Document(Vec<u8>);

impl Document {
    fn field(&mut self, name: &str, value: &str) -> io::Result<()> {
        write!(self, "{name}: ")?;
        self.quoted(value)?;
        self.write_all(b"\n")
    }

    fn tag(&mut self, name: &str, value: &str) -> io::Result<()> {
        self.quoted(name)?;
        self.write_all(b": ")?;
        self.quoted(value)?;
        self.write_all(b"\n")
    }

    fn quoted(&mut self, value: &str) -> io::Result<()> {
        serde_json::Serializer::new(self)
            .serialize_str(value)
            .map_err(io::Error::other)
    }
}

impl Write for Document {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let escapes = bytes
            .iter()
            .filter(|&&byte| matches!(byte, b'<' | b'>' | b'&'))
            .count();
        if bytes.len().saturating_add(escapes.saturating_mul(5)) > MAX_DOCUMENT_BYTES - self.0.len()
        {
            return Err(io::Error::other("Media inventory exceeds its byte limit"));
        }
        // A misplaced file extension still cannot make metadata become HTML markup.
        for &byte in bytes {
            match byte {
                b'<' => self.0.extend_from_slice(b"\\u003c"),
                b'>' => self.0.extend_from_slice(b"\\u003e"),
                b'&' => self.0.extend_from_slice(b"\\u0026"),
                _ => self.0.push(byte),
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
