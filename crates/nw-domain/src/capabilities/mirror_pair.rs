//! Exact reviewed routes for the bounded H.264 mirror objective.
use crate::{
    DomainError, Result,
    avc_export::{ComputePolicy, VerifiedQualityObjective},
    mux::CleanAction,
    records::Plan,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct H264MirrorPlanReference {
    pub id: String,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct H264MirrorPairInput {
    pub cpu: H264MirrorPlanReference,
    pub nvidia: H264MirrorPlanReference,
}

impl H264MirrorPairInput {
    pub fn validate(&self) -> Result<()> {
        for plan in [&self.cpu, &self.nvidia] {
            crate::projects::validate_id(&plan.id)?;
            if plan.sha256.len() != 64
                || !plan
                    .sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(crate::projects::invalid(
                    "Enter both exact reviewed plan SHA-256 values",
                ));
            }
        }
        if self.cpu.id == self.nvidia.id || self.cpu.sha256 == self.nvidia.sha256 {
            return Err(crate::projects::invalid(
                "Use separate CPU and NVIDIA mirror reviews",
            ));
        }
        Ok(())
    }
}

/// Review of two existing recipes bound to a fresh owner observation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct H264MirrorPairReview {
    pub schema_version: u32,
    pub plans: H264MirrorPairInput,
    pub expires_at: String,
    #[schemars(extend("pattern" = "^[0-9a-f]{64}$"))]
    pub pair_sha256: String,
}

pub fn require_equivalent_h264_mirror_plans(cpu: &Plan, nvidia: &Plan) -> Result<()> {
    use VerifiedQualityObjective::H264SdrMirrorV1;

    let incompatible = || {
        DomainError::new(
            "INVALID_PLAN",
            "The pair requires equivalent verified CPU and NVIDIA H.264 mirror reviews for one new destination",
        )
    };
    if !matches!(
        cpu.avc_export
            .as_ref()
            .and_then(|settings| settings.compute.as_ref()),
        Some(ComputePolicy::CpuVerified {
            objective: H264SdrMirrorV1
        })
    ) || !matches!(
        nvidia
            .avc_export
            .as_ref()
            .and_then(|settings| settings.compute.as_ref()),
        Some(ComputePolicy::GpuVerified {
            objective: H264SdrMirrorV1,
            ..
        })
    ) || nvidia.nvidia_binding.is_none()
        || cpu.nvidia_binding.is_some()
        || cpu.resolution.action != CleanAction::Remux
        || nvidia.resolution.action != CleanAction::Remux
        || cpu.reviewed_output_replacement().is_some()
        || nvidia.reviewed_output_replacement().is_some()
    {
        return Err(incompatible());
    }

    // Each actual invocation is checked against its own typed plan by the
    // caller. Compare the remaining complete contract without issuance data
    // or recipe-specific arguments, reasons and device binding.
    let mut comparable = nvidia.clone();
    normalize_issuance(&mut comparable, cpu);
    comparable.argv_template.clone_from(&cpu.argv_template);
    comparable
        .resolution
        .reasons
        .clone_from(&cpu.resolution.reasons);
    comparable.nvidia_binding = None;
    comparable
        .avc_export
        .as_mut()
        .ok_or_else(incompatible)?
        .compute = cpu
        .avc_export
        .as_ref()
        .and_then(|settings| settings.compute.clone());
    if serde_json::to_value(&comparable).map_err(|_| incompatible())?
        != serde_json::to_value(cpu).map_err(|_| incompatible())?
    {
        return Err(incompatible());
    }
    Ok(())
}

/// Compare two validated NVIDIA mirror plans after allowing a distinct reviewed witness destination.
pub fn require_matching_h264_nvidia_witness(nvidia: &Plan, witness: &Plan) -> Result<()> {
    let incompatible = || {
        DomainError::new(
            "INVALID_PLAN",
            "The completed NVIDIA mirror differs from the reviewed route contract",
        )
    };
    let mut comparable = witness.clone();
    normalize_issuance(&mut comparable, nvidia);
    comparable.output.clone_from(&nvidia.output);

    let destination = &nvidia
        .required_rights
        .as_ref()
        .ok_or_else(incompatible)?
        .output_create;
    let observed = &mut comparable
        .required_rights
        .as_mut()
        .ok_or_else(incompatible)?
        .output_create;
    // Both destination parents are independently verified by the owner query.
    // Keep the complete source/probe, collision behavior, argv, typed settings,
    // limits, verification and authorization in the comparison.
    observed.path.clone_from(&destination.path);
    observed
        .parent_object
        .clone_from(&destination.parent_object);
    if serde_json::to_value(&comparable).map_err(|_| incompatible())?
        != serde_json::to_value(nvidia).map_err(|_| incompatible())?
    {
        return Err(incompatible());
    }
    Ok(())
}

fn normalize_issuance(comparable: &mut Plan, reviewed: &Plan) {
    comparable.id.clone_from(&reviewed.id);
    comparable.hash.clone_from(&reviewed.hash);
    comparable.created_at.clone_from(&reviewed.created_at);
    comparable.expires_at.clone_from(&reviewed.expires_at);
}
