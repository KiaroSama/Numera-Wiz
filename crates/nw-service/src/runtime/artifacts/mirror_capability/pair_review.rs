//! Bind locally retained exact plans to the same freshly measured GPU witness.
use super::*;
use nw_domain::{
    capabilities::{
        H264MirrorPairReview, H264MirrorPlanReference, require_equivalent_h264_mirror_plans,
        require_matching_h264_nvidia_witness,
    },
    records::Plan,
};

impl Service {
    pub(super) fn review_h264_mirror_pair(
        &self,
        context: &Context,
        witness: &Job,
        request: &H264MirrorPairInput,
        receipt: &H264MirrorCapabilityReceipt,
    ) -> Result<H264MirrorPairReview> {
        let invalid = || {
            DomainError::new(
                "INVALID_PLAN",
                "Mirror pair plans must match the current owner and settled media evidence",
            )
        };
        if context.principal != self.owner().principal {
            return Err(DomainError::new(
                "PERMISSION_DENIED",
                "Only the local owner can review a mirror pair",
            ));
        }
        let eligible = |reference: &H264MirrorPlanReference| -> Result<Plan> {
            let plan = self
                .store
                .get_plan(&reference.id)?
                .ok_or_else(DomainError::object_not_found)?;
            if plan.id != reference.id
                || plan.hash != reference.sha256
                || plan.creator != context.principal
            {
                return Err(invalid());
            }
            self.engine()?.validate_plan(&plan)?;
            Ok(plan)
        };
        let cpu = eligible(&request.cpu)?;
        let nvidia = eligible(&request.nvidia)?;
        require_equivalent_h264_mirror_plans(&cpu, &nvidia)?;
        self.guard_nvidia_submission(context, &nvidia)?;
        self.plan_source_path(context, &cpu)?;
        self.plan_output_path(context, &cpu)?;
        nw_engine::output_parent_stamp(&cpu)?.revalidate()?;

        nw_engine::output_parent_stamp(&witness.plan)?.revalidate()?;
        require_matching_h264_nvidia_witness(&nvidia, &witness.plan)?;
        if nvidia.nvidia_binding.as_ref() != Some(&receipt.device)
            || receipt.owner_epoch != self.epoch
        {
            return Err(invalid());
        }
        let expires = nw_domain::media_execution::exact(&cpu.expires_at)?
            .min(nw_domain::media_execution::exact(&nvidia.expires_at)?);
        if expires <= self.clock.now()? {
            return Err(DomainError::new(
                "PLAN_EXPIRED",
                "Review both mirror routes again before comparing the pair",
            ));
        }
        let expires_at = expires.to_string();
        let payload = serde_json::to_vec(&(
            "numera-h264-mirror-pair-v1",
            self.store.root_id(),
            request,
            &expires_at,
            receipt,
        ))
        .map_err(|_| invalid())?;
        Ok(H264MirrorPairReview {
            schema_version: 1,
            plans: request.clone(),
            expires_at,
            pair_sha256: nw_domain::projects::hash(&payload),
        })
    }
}
