//! Full effect catalog CLI subcommands shared by `Numera-Wiz` and `Numera-Wiz-cli`.
use super::*;
use nw_domain::effect_catalog::{
    self, ApplyInput, EffectDomain, InspectInput, ListInput, PlanInput,
};
use std::collections::BTreeMap;

const DEFAULT_LIST_LIMIT: u32 = effect_catalog::DEFAULT_LIST_LIMIT as u32;
const MAX_LIST_LIMIT: u32 = effect_catalog::MAX_LIST_LIMIT as u32;
const DEFAULT_WIDTH: u32 = 1920;
const DEFAULT_HEIGHT: u32 = 1080;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum EffectDomainArg {
    Video,
    Audio,
    Transition,
    Graphic,
    Clip,
    #[value(name = "project_parameter")]
    ProjectParameter,
}

impl From<EffectDomainArg> for EffectDomain {
    fn from(value: EffectDomainArg) -> Self {
        match value {
            EffectDomainArg::Video => Self::Video,
            EffectDomainArg::Audio => Self::Audio,
            EffectDomainArg::Transition => Self::Transition,
            EffectDomainArg::Graphic => Self::Graphic,
            EffectDomainArg::Clip => Self::Clip,
            EffectDomainArg::ProjectParameter => Self::ProjectParameter,
        }
    }
}

#[derive(Args, Debug)]
pub struct EffectsListArgs {
    /// Restrict results to one effect domain.
    #[arg(long, value_enum)]
    pub domain: Option<EffectDomainArg>,
    /// Restrict results to an exact or matching category name.
    #[arg(long)]
    pub category: Option<String>,
    /// Match capability ID, label, category, or FFmpeg filter name.
    #[arg(long)]
    pub search: Option<String>,
    /// Show only GPU-capable effects.
    #[arg(long)]
    pub gpu_only: bool,
    /// Show only runnable effects.
    #[arg(long)]
    pub runnable_only: bool,
    /// Maximum number of entries to return.
    #[arg(
        long,
        default_value_t = DEFAULT_LIST_LIMIT,
        value_parser = clap::value_parser!(u32).range(1..=(MAX_LIST_LIMIT as i64))
    )]
    pub limit: u32,
    /// Zero-based index of the first entry to return.
    #[arg(long, default_value_t = 0)]
    pub offset: usize,
}

#[derive(Args, Debug)]
pub struct EffectsInspectArgs {
    /// Canonical capability ID to inspect.
    pub capability_id: String,
}

#[derive(Args, Debug)]
pub struct EffectsPlanArgs {
    /// Canonical capability ID to plan.
    pub capability_id: String,
    /// Numeric effect parameter override in `key=value` format.
    #[arg(long = "param", value_parser = parse_param)]
    pub params: Vec<(String, f64)>,
    /// Prefer a hardware GPU filter path when supported.
    #[arg(long)]
    pub prefer_gpu: bool,
    /// Target frame width for planning.
    #[arg(long, default_value_t = DEFAULT_WIDTH, value_parser = clap::value_parser!(u32).range(16..=16384))]
    pub width: u32,
    /// Target frame height for planning.
    #[arg(long, default_value_t = DEFAULT_HEIGHT, value_parser = clap::value_parser!(u32).range(16..=16384))]
    pub height: u32,
}

#[derive(Args, Debug)]
pub struct EffectsApplyArgs {
    /// Canonical capability ID to apply.
    pub capability_id: String,
    /// Target project ID.
    #[arg(long)]
    pub project: String,
    /// Target clip ID inside the project.
    #[arg(long)]
    pub clip: String,
    /// Numeric effect parameter override in `key=value` format.
    #[arg(long = "param", value_parser = parse_param)]
    pub params: Vec<(String, f64)>,
    /// Prefer a hardware GPU filter path when supported.
    #[arg(long)]
    pub prefer_gpu: bool,
}

#[derive(Subcommand, Debug)]
pub enum Effects {
    /// Browse and filter the full canonical effect catalog.
    List(EffectsListArgs),
    /// Inspect full metadata, FFmpeg filters, and alternatives for one effect.
    Inspect(EffectsInspectArgs),
    /// Plan an FFmpeg filter graph or lowering route without mutating a project.
    Plan(EffectsPlanArgs),
    /// Apply a catalog effect to a project clip.
    Apply(EffectsApplyArgs),
}

impl Effects {
    pub(super) fn prepare(self) -> Result<Request> {
        match self {
            Self::List(args) => Ok(query(
                effect_catalog::LIST_COMMAND,
                serde_json::to_value(ListInput {
                    domain: args.domain.map(Into::into),
                    category: trim_optional(args.category),
                    disposition: None,
                    search: trim_optional(args.search),
                    gpu_only: args.gpu_only.then_some(true),
                    runnable_only: args.runnable_only.then_some(true),
                    limit: Some(args.limit as usize),
                    offset: Some(args.offset),
                })?,
            )),
            Self::Inspect(args) => {
                let capability_id = require_non_empty(&args.capability_id, "capability_id")?;
                Ok(query(
                    effect_catalog::INSPECT_COMMAND,
                    serde_json::to_value(InspectInput { capability_id })?,
                ))
            }
            Self::Plan(args) => {
                let capability_id = require_non_empty(&args.capability_id, "capability_id")?;
                let params = collect_params(args.params)?;
                Ok(query(
                    effect_catalog::PLAN_COMMAND,
                    serde_json::to_value(PlanInput {
                        capability_id,
                        params,
                        prefer_gpu: args.prefer_gpu.then_some(true),
                        width: Some(args.width),
                        height: Some(args.height),
                    })?,
                ))
            }
            Self::Apply(args) => {
                let capability_id = require_non_empty(&args.capability_id, "capability_id")?;
                let project_id = require_non_empty(&args.project, "project")?;
                let clip_id = require_non_empty(&args.clip, "clip")?;
                let params = collect_params(args.params)?;
                Ok(query(
                    effect_catalog::APPLY_COMMAND,
                    serde_json::to_value(ApplyInput {
                        project_id,
                        clip_id,
                        capability_id,
                        params,
                        prefer_gpu: args.prefer_gpu.then_some(true),
                    })?,
                ))
            }
        }
    }
}

fn parse_param(raw: &str) -> std::result::Result<(String, f64), String> {
    let Some((raw_key, raw_value)) = raw.split_once('=') else {
        return Err(format!("expected key=value, got '{raw}'"));
    };
    let key = raw_key.trim();
    if key.is_empty() {
        return Err(format!("parameter key cannot be empty in '{raw}'"));
    }
    let value_str = raw_value.trim();
    if value_str.is_empty() {
        return Err(format!("parameter value cannot be empty for '{key}'"));
    }
    let value: f64 = value_str
        .parse()
        .map_err(|_| format!("invalid numeric value '{value_str}' for parameter '{key}'"))?;
    if !value.is_finite() {
        return Err(format!("parameter '{key}' must be a finite number"));
    }
    Ok((key.to_owned(), value))
}

fn collect_params(pairs: Vec<(String, f64)>) -> Result<BTreeMap<String, f64>> {
    let mut map = BTreeMap::new();
    for (key, value) in pairs {
        if !value.is_finite() {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("Parameter '{key}' must be a finite number"),
            )
            .field("params")
            .into());
        }
        if map.insert(key.clone(), value).is_some() {
            return Err(DomainError::new(
                "VALIDATION_ERROR",
                format!("Duplicate parameter '{key}'"),
            )
            .field("params")
            .into());
        }
    }
    effect_catalog::validate_params(&map)?;
    Ok(map)
}

fn require_non_empty(raw: &str, field: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(
            DomainError::new("VALIDATION_ERROR", format!("{field} cannot be empty"))
                .field(field)
                .into(),
        );
    }
    Ok(trimmed.to_owned())
}

fn trim_optional(raw: Option<String>) -> Option<String> {
    raw.and_then(|value| {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[derive(Parser)]
    struct TestCli {
        #[command(subcommand)]
        effects: Effects,
    }

    #[test]
    fn list_builds_canonical_request_with_all_filters() {
        let cli = TestCli::try_parse_from([
            "nw",
            "list",
            "--domain",
            "project_parameter",
            "--category",
            "Color",
            "--search",
            "curves",
            "--gpu-only",
            "--runnable-only",
            "--limit",
            "25",
            "--offset",
            "50",
        ])
        .expect("list parses");
        let req = cli.effects.prepare().expect("list prepares");
        assert_eq!(req.command.id, effect_catalog::LIST_COMMAND);
        assert_eq!(
            req.params,
            json!({
                "domain": "project_parameter",
                "category": "Color",
                "disposition": null,
                "search": "curves",
                "gpu_only": true,
                "runnable_only": true,
                "limit": 25,
                "offset": 50
            })
        );
    }

    #[test]
    fn list_uses_defaults_and_trims_empty_filters() {
        let cli = TestCli::try_parse_from(["nw", "list", "--search", "   ", "--category", ""])
            .expect("list defaults parse");
        let req = cli.effects.prepare().expect("list defaults prepare");
        assert_eq!(req.command.id, effect_catalog::LIST_COMMAND);
        assert_eq!(req.params["domain"], Value::Null);
        assert_eq!(req.params["category"], Value::Null);
        assert_eq!(req.params["search"], Value::Null);
        assert_eq!(req.params["gpu_only"], Value::Null);
        assert_eq!(req.params["runnable_only"], Value::Null);
        assert_eq!(req.params["limit"], DEFAULT_LIST_LIMIT);
        assert_eq!(req.params["offset"], 0);
    }

    #[test]
    fn inspect_builds_canonical_request_and_rejects_blank_id() {
        let cli = TestCli::try_parse_from(["nw", "inspect", " video.blur.gaussian "])
            .expect("inspect parses");
        let req = cli.effects.prepare().expect("inspect prepares");
        assert_eq!(req.command.id, effect_catalog::INSPECT_COMMAND);
        assert_eq!(
            req.params,
            json!({ "capability_id": "video.blur.gaussian" })
        );

        let blank = TestCli::try_parse_from(["nw", "inspect", "   "]).expect("blank parses");
        assert!(blank.effects.prepare().is_err());
    }

    #[test]
    fn plan_builds_canonical_request_with_params_and_gpu() {
        let cli = TestCli::try_parse_from([
            "nw",
            "plan",
            "video.color.eq",
            "--param",
            "brightness=0.15",
            "--param",
            "contrast=1.2",
            "--prefer-gpu",
            "--width",
            "3840",
            "--height",
            "2160",
        ])
        .expect("plan parses");
        let req = cli.effects.prepare().expect("plan prepares");
        assert_eq!(req.command.id, effect_catalog::PLAN_COMMAND);
        assert_eq!(
            req.params,
            json!({
                "capability_id": "video.color.eq",
                "params": {
                    "brightness": 0.15,
                    "contrast": 1.2
                },
                "prefer_gpu": true,
                "width": 3840,
                "height": 2160
            })
        );
    }

    #[test]
    fn apply_builds_canonical_request_and_validates_ids() {
        let cli = TestCli::try_parse_from([
            "nw",
            "apply",
            "audio.loudnorm",
            "--project",
            "proj-1",
            "--clip",
            "clip-9",
            "--param",
            "target_lufs=-14.0",
            "--prefer-gpu",
        ])
        .expect("apply parses");
        let req = cli.effects.prepare().expect("apply prepares");
        assert_eq!(req.command.id, effect_catalog::APPLY_COMMAND);
        assert_eq!(
            req.params,
            json!({
                "project_id": "proj-1",
                "clip_id": "clip-9",
                "capability_id": "audio.loudnorm",
                "params": {
                    "target_lufs": -14.0
                },
                "prefer_gpu": true
            })
        );

        let empty_clip = TestCli::try_parse_from([
            "nw",
            "apply",
            "audio.loudnorm",
            "--project",
            "proj-1",
            "--clip",
            " ",
        ])
        .expect("empty clip parses");
        assert!(empty_clip.effects.prepare().is_err());
    }

    #[test]
    fn malformed_or_duplicate_params_are_rejected() {
        for bad in [
            "missing_equals",
            "=1.0",
            "gain=",
            "gain=abc",
            "gain=NaN",
            "gain=inf",
        ] {
            assert!(parse_param(bad).is_err(), "expected error for '{bad}'");
        }
        assert_eq!(
            parse_param(" gain = -2.5 ").unwrap(),
            ("gain".to_owned(), -2.5)
        );
        assert!(
            collect_params(vec![("gain".to_owned(), 1.0), ("gain".to_owned(), 2.0)]).is_err(),
            "duplicate param keys must fail"
        );
    }
}
