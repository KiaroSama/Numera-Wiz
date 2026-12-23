//! Canonical donor-derived effect catalog contracts, registry, and filtering.
//!
//! All 481 canonical capabilities from
//! `docs/research-pack/research_v7/donor-effects-coverage-v7.csv` are indexed
//! here with deterministic ordering, O(1) lookup, bounded listing, and strict
//! parameter validation.

mod audio_and_clip;
mod transitions;
mod video_blur_key_mask;
mod video_color_light;
mod video_generate_other;
mod video_geometry_warp;

#[cfg(test)]
mod tests;

use crate::{DomainError, Result};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

pub const LIST_COMMAND: &str = "effects.catalog.list";
pub const INSPECT_COMMAND: &str = "effects.catalog.inspect";
pub const PLAN_COMMAND: &str = "effects.catalog.plan";
pub const APPLY_COMMAND: &str = "effects.catalog.apply";

pub const DEFAULT_LIST_LIMIT: usize = 50;
pub const MAX_LIST_LIMIT: usize = 100;
pub const MAX_PARAMS: usize = 32;
pub const MAX_PARAM_KEY_LEN: usize = 64;
pub const MAX_PARAM_ABS_VALUE: f64 = 1_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EffectDomain {
    Video,
    Audio,
    Transition,
    Graphic,
    Clip,
    ProjectParameter,
}

impl EffectDomain {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Transition => "transition",
            Self::Graphic => "graphic",
            Self::Clip => "clip",
            Self::ProjectParameter => "project_parameter",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EffectDisposition {
    Native,
    Composed,
    Component,
    Application,
    Unsupported,
}

impl EffectDisposition {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Composed => "composed",
            Self::Component => "component",
            Self::Application => "application",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectDescriptor {
    pub capability_id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub domain: EffectDomain,
    pub disposition: EffectDisposition,
    pub lowering_owner: &'static str,
    pub ffmpeg_filters: &'static str,
    pub gpu_capable: bool,
    pub runnable: bool,
    pub donor_sources: &'static str,
    pub alternative_hint: &'static str,
}

#[allow(clippy::too_many_arguments)]
pub(super) const fn e(
    capability_id: &'static str,
    label: &'static str,
    category: &'static str,
    domain: EffectDomain,
    disposition: EffectDisposition,
    lowering_owner: &'static str,
    ffmpeg_filters: &'static str,
    gpu_capable: bool,
    runnable: bool,
    donor_sources: &'static str,
    alternative_hint: &'static str,
) -> EffectDescriptor {
    EffectDescriptor {
        capability_id,
        label,
        category,
        domain,
        disposition,
        lowering_owner,
        ffmpeg_filters,
        gpu_capable,
        runnable,
        donor_sources,
        alternative_hint,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EffectCounts {
    pub total: usize,
    pub admitted: usize,
    pub native: usize,
    pub composed: usize,
    pub component: usize,
    pub application: usize,
    pub unsupported: usize,
    pub gpu_capable: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EffectSummary {
    pub capability_id: String,
    pub label: String,
    pub category: String,
    pub domain: EffectDomain,
    pub disposition: EffectDisposition,
    pub lowering_owner: String,
    pub ffmpeg_filters: String,
    pub gpu_capable: bool,
    pub runnable: bool,
    pub donor_sources: String,
    pub alternative_hint: String,
}

impl From<&EffectDescriptor> for EffectSummary {
    fn from(d: &EffectDescriptor) -> Self {
        Self {
            capability_id: d.capability_id.to_owned(),
            label: d.label.to_owned(),
            category: d.category.to_owned(),
            domain: d.domain,
            disposition: d.disposition,
            lowering_owner: d.lowering_owner.to_owned(),
            ffmpeg_filters: d.ffmpeg_filters.to_owned(),
            gpu_capable: d.gpu_capable,
            runnable: d.runnable,
            donor_sources: d.donor_sources.to_owned(),
            alternative_hint: d.alternative_hint.to_owned(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListInput {
    #[serde(default)]
    pub domain: Option<EffectDomain>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub disposition: Option<EffectDisposition>,
    #[serde(default)]
    pub search: Option<String>,
    #[serde(default)]
    pub gpu_only: Option<bool>,
    #[serde(default)]
    pub runnable_only: Option<bool>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub offset: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListResult {
    pub total: usize,
    pub offset: usize,
    pub items: Vec<EffectSummary>,
    pub counts: EffectCounts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectInput {
    pub capability_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlanInput {
    pub capability_id: String,
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    #[serde(default)]
    pub prefer_gpu: Option<bool>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyInput {
    pub project_id: String,
    pub clip_id: String,
    pub capability_id: String,
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    #[serde(default)]
    pub prefer_gpu: Option<bool>,
}

fn build_catalog() -> Vec<EffectDescriptor> {
    let slices: [&[EffectDescriptor]; 6] = [
        audio_and_clip::ENTRIES,
        transitions::ENTRIES,
        video_color_light::ENTRIES,
        video_blur_key_mask::ENTRIES,
        video_geometry_warp::ENTRIES,
        video_generate_other::ENTRIES,
    ];
    let total: usize = slices.iter().map(|s| s.len()).sum();
    let mut entries = Vec::with_capacity(total);
    for slice in slices {
        entries.extend_from_slice(slice);
    }
    entries.sort_by(|a, b| a.capability_id.cmp(b.capability_id));
    entries
}

/// Returns the complete, deterministically sorted catalog of canonical effects.
pub fn catalog() -> &'static [EffectDescriptor] {
    static CATALOG: OnceLock<Vec<EffectDescriptor>> = OnceLock::new();
    CATALOG.get_or_init(build_catalog)
}

/// O(1) lookup by exact canonical capability ID.
pub fn lookup(id: &str) -> Option<&'static EffectDescriptor> {
    static INDEX: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        catalog()
            .iter()
            .enumerate()
            .map(|(idx, entry)| (entry.capability_id, idx))
            .collect()
    });
    index.get(id).and_then(|&idx| catalog().get(idx))
}

/// Returns aggregate counts across the entire canonical catalog.
pub fn counts() -> EffectCounts {
    let mut c = EffectCounts::default();
    for entry in catalog() {
        c.total += 1;
        match entry.disposition {
            EffectDisposition::Native => c.native += 1,
            EffectDisposition::Composed => c.composed += 1,
            EffectDisposition::Component => c.component += 1,
            EffectDisposition::Application => c.application += 1,
            EffectDisposition::Unsupported => c.unsupported += 1,
        }
        if entry.runnable {
            c.admitted += 1;
        }
        if entry.gpu_capable {
            c.gpu_capable += 1;
        }
    }
    c
}

/// Bounded, deterministic filter and search over the canonical catalog.
pub fn list(input: &ListInput) -> Result<ListResult> {
    let limit = input.limit.unwrap_or(DEFAULT_LIST_LIMIT);
    if limit == 0 || limit > MAX_LIST_LIMIT {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            format!("limit must be between 1 and {MAX_LIST_LIMIT}"),
        )
        .field("limit"));
    }
    let offset = input.offset.unwrap_or(0);
    let category_filter = input
        .category
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let search_filter = input
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase);
    let gpu_only = input.gpu_only.unwrap_or(false);
    let runnable_only = input.runnable_only.unwrap_or(false);

    let matched: Vec<&EffectDescriptor> = catalog()
        .iter()
        .filter(|entry| input.domain.is_none_or(|d| entry.domain == d))
        .filter(|entry| input.disposition.is_none_or(|d| entry.disposition == d))
        .filter(|entry| !gpu_only || entry.gpu_capable)
        .filter(|entry| !runnable_only || entry.runnable)
        .filter(|entry| {
            category_filter
                .as_deref()
                .is_none_or(|cat| entry.category.to_ascii_lowercase() == cat)
        })
        .filter(|entry| {
            search_filter.as_deref().is_none_or(|q| {
                entry.capability_id.to_ascii_lowercase().contains(q)
                    || entry.label.to_ascii_lowercase().contains(q)
                    || entry.category.to_ascii_lowercase().contains(q)
                    || entry.ffmpeg_filters.to_ascii_lowercase().contains(q)
            })
        })
        .collect();

    let total = matched.len();
    let items = matched
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(EffectSummary::from)
        .collect();

    Ok(ListResult {
        total,
        offset,
        items,
        counts: counts(),
    })
}

/// Validates numeric effect parameters before planning or application.
pub fn validate_params(params: &BTreeMap<String, f64>) -> Result<()> {
    if params.len() > MAX_PARAMS {
        return Err(DomainError::new(
            "VALIDATION_ERROR",
            format!("params must contain at most {MAX_PARAMS} entries"),
        )
        .field("params"));
    }
    for (key, value) in params {
        if key.is_empty() || key.len() > MAX_PARAM_KEY_LEN {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("parameter key length must be between 1 and {MAX_PARAM_KEY_LEN}"),
            )
            .field("params"));
        }
        if !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
        {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("parameter key '{key}' contains unsafe characters"),
            )
            .field("params"));
        }
        if !value.is_finite() {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("parameter '{key}' must be a finite number"),
            )
            .field("params"));
        }
        if value.abs() > MAX_PARAM_ABS_VALUE {
            return Err(DomainError::new(
                "INVALID_RANGE",
                format!("parameter '{key}' exceeds safe absolute bound {MAX_PARAM_ABS_VALUE}"),
            )
            .field("params"));
        }
    }
    Ok(())
}
