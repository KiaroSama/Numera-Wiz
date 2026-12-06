//! Lower source-clock dip arms to FFmpeg on the normalized picture raster.
use nw_domain::{
    Result,
    projects::{
        invalid,
        transitions::{DipArm, DipSide},
    },
    time::Rational,
};
use std::fmt::Write as _;

pub(super) fn append(
    chain: &mut String,
    arm: &DipArm,
    start: Rational,
    source_step: Rational,
    frames: u64,
) -> Result<()> {
    if frames > 1 && source_step != arm.source_frame_step {
        return Err(invalid("Dip requires the authored source-frame grid"));
    }
    let step = arm.source_frame_step;
    let offset = start
        .checked_sub(arm.source_anchor)?
        .checked_mul(Rational::new(step.denominator(), step.numerator())?)?;
    if offset.denominator() != 1 {
        return Err(invalid(
            "Dip source capture does not land on the authored frame grid",
        ));
    }
    let offset = i128::from(offset.numerator());
    let last = i128::from(frames - 1);
    let extent = i128::from(arm.frames_per_side);
    let (active_start, active_end) = match arm.side {
        DipSide::Outgoing => ((1 - offset).max(0), last),
        DipSide::Incoming => (0, (extent - 1 - offset).min(last)),
    };
    if active_start > active_end {
        return Ok(());
    }

    let progress = format!("clip(({offset})+N,0,{extent})");
    let weight = match arm.side {
        DipSide::Outgoing => format!("{extent}-{progress}"),
        DipSide::Incoming => progress,
    };
    chain.push_str(",format=gbrap,geq=");
    for component in ["r", "g", "b"] {
        write!(
            chain,
            "{component}='floor({component}(X,Y)*({weight})/{extent}+0.5)':"
        )
        .expect("String formatting is infallible");
    }
    chain.push_str("a='alpha(X,Y)':interpolation=nearest");
    if (active_start, active_end) != (0, last) {
        write!(chain, ":enable='between(n,{active_start},{active_end})'")
            .expect("String formatting is infallible");
    }
    chain.push_str(",format=bgra");
    Ok(())
}
