//! Export declared inventory from one registered probe without opening media.
use crate::{DomainError, Result, projects::hash, records::Asset};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const COMMAND: &str = "media.report";
pub const MAX_HTML_BYTES: usize = 32 * 1024;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Input {
    #[schemars(length(min = 1, max = 128))]
    pub asset_id: String,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    RegisteredProbe,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub asset_id: String,
    pub source_sha256: String,
    pub origin: Origin,
    #[schemars(length(min = 1, max = 32768))]
    pub document: String,
    pub document_sha256: String,
}

pub fn render(asset: &Asset) -> Result<Report> {
    let mut html = Html(String::from(concat!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\n",
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; base-uri 'none'; form-action 'none'\">\n",
        "<title>Numera Wiz media inventory</title></head><body>\n",
        "<h1>Media inventory</h1>\n",
        "<p>Declared fields from the registered probe.</p>\n<dl>\n"
    )));
    html.entry("Asset", &asset.display_name)?;
    html.entry("Registered SHA-256", &asset.identity.sha256)?;
    html.entry("Container", &asset.probe.format)?;
    if let Some(duration) = asset.probe.container_duration {
        html.entry(
            "Declared container duration (seconds)",
            &format!("{}/{}", duration.numerator(), duration.denominator()),
        )?;
    }
    html.0.push_str("</dl>\n");
    if !asset.probe.global_tags.is_empty() {
        html.0.push_str("<h2>Container tags</h2>\n<dl>\n");
        html.tags(&asset.probe.global_tags)?;
        html.0.push_str("</dl>\n");
    }
    for stream in &asset.probe.streams {
        html.0.push_str("<h2>Original stream ");
        html.0.push_str(&stream.index.to_string());
        html.0.push_str("</h2>\n<dl>\n");
        html.entry("Kind", &format!("{:?}", stream.kind))?;
        html.entry("Codec", &stream.codec)?;
        html.tags(&stream.tags)?;
        for disposition in &stream.dispositions {
            html.entry("Disposition", disposition)?;
        }
        html.0.push_str("</dl>\n");
    }
    html.0.push_str("</body></html>\n");
    html.check()?;
    let document = html.0;
    Ok(Report {
        asset_id: asset.id.clone(),
        source_sha256: asset.identity.sha256.clone(),
        origin: Origin::RegisteredProbe,
        document_sha256: hash(document.as_bytes()),
        document,
    })
}

struct Html(String);
impl Html {
    fn check(&self) -> Result<()> {
        if self.0.len() > MAX_HTML_BYTES {
            return Err(DomainError::new(
                "RESOURCE_LIMIT",
                "The registered inventory exceeds the 32 KiB HTML report limit",
            ));
        }
        Ok(())
    }

    fn tags(&mut self, tags: &BTreeMap<String, String>) -> Result<()> {
        for (name, value) in tags {
            self.entry(name, value)?;
        }
        Ok(())
    }

    fn entry(&mut self, name: &str, value: &str) -> Result<()> {
        self.0.push_str("<dt>");
        self.text(name)?;
        self.0.push_str("</dt><dd>");
        self.text(value)?;
        self.0.push_str("</dd>\n");
        self.check()
    }

    fn text(&mut self, value: &str) -> Result<()> {
        for character in value.chars() {
            match character {
                '&' => self.0.push_str("&amp;"),
                '<' => self.0.push_str("&lt;"),
                '>' => self.0.push_str("&gt;"),
                '"' => self.0.push_str("&quot;"),
                '\'' => self.0.push_str("&#39;"),
                '\0' => self.0.push('\u{fffd}'),
                _ => self.0.push(character),
            }
            self.check()?;
        }
        Ok(())
    }
}
