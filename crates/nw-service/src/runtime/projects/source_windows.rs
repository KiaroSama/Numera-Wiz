//! Bind project source placement and boundary edits to the held original stream clock.
use super::*;
use nw_domain::{media::registered_source_clock, projects::source_clock::Axis, time::Rational};

pub(super) fn record_placement_clock(
    binding: &mut SourceBinding,
    asset: &Asset,
    range: &SourceSpan,
    requested_clock: Option<PlaceSourceClock>,
) -> Result<()> {
    let SourceBinding::Registered {
        source_clock,
        stream_index,
        ..
    } = binding
    else {
        return Err(domain::invalid("A source clock requires registered media"));
    };
    let explicit_relative = matches!(requested_clock, Some(PlaceSourceClock::AssetRelative));
    let axis = if explicit_relative {
        Axis::AssetRelative
    } else {
        Axis::OriginalPts
    };
    let observed = match registered_source_clock(asset, *stream_index, axis) {
        Ok(clock) => clock,
        Err(error) if !explicit_relative && error.code == "UNSUPPORTED_SOURCE_CLOCK" => {
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    observed.relative_window(*range)?;
    // Keep the requested axis even when both clocks share a proved zero origin.
    if explicit_relative || observed.asset_origin != Rational::ZERO {
        *source_clock = Some(observed);
    }
    Ok(())
}

impl Service {
    pub(super) fn prepare_window_sources(
        &self,
        context: &Context,
        checks: Vec<(SourceBinding, SourceSpan)>,
        cancel: &CancellationToken,
    ) -> Result<Vec<HeldSource>> {
        let mut held = BTreeMap::new();
        for (binding, range) in checks {
            let SourceBinding::Registered {
                asset_id,
                content_sha256,
                probe_sha256,
                stream_index,
                media_kind,
                source_clock,
                ..
            } = binding
            else {
                continue;
            };
            let source = match held.entry(asset_id.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let (_, source) =
                        self.registered_project_source(context, &asset_id, stream_index, cancel)?;
                    entry.insert(source)
                }
            };
            if !matches!(
                registered_binding(&source.asset, stream_index)?,
                SourceBinding::Registered { content_sha256: content, probe_sha256: probe, media_kind: kind, .. }
                    if content == content_sha256 && probe == probe_sha256 && kind == media_kind
            ) {
                return Err(DomainError::new(
                    "SOURCE_CHANGED",
                    "Registered source differs from the committed clip binding",
                ));
            }
            let axis = source_clock.map_or(Axis::AssetRelative, |clock| clock.axis);
            let observed = match registered_source_clock(&source.asset, stream_index, axis) {
                Ok(clock) => clock,
                Err(error)
                    if source_clock.is_none()
                        && error.code == "UNSUPPORTED_SOURCE_CLOCK"
                        && nw_domain::media::declared_relative_stream_window(
                            &source.asset,
                            stream_index,
                        )?
                        .is_none() =>
                {
                    return Err(missing_extent());
                }
                Err(error) => return Err(error),
            };
            if let Some(recorded) = source_clock {
                if recorded != observed {
                    return Err(DomainError::new(
                        "SOURCE_CHANGED",
                        "Registered presentation clock differs from the committed source",
                    ));
                }
            } else if observed.asset_origin != Rational::ZERO {
                return Err(domain::source_clock::review_required());
            }
            if observed.stream_end.is_none() {
                return Err(missing_extent());
            }
            observed.relative_window(range)?;
        }
        Ok(held.into_values().collect())
    }
}

fn missing_extent() -> DomainError {
    DomainError::new(
        "SOURCE_EXTENT_UNAVAILABLE",
        "Extending the source window requires a declared stream interval",
    )
}

pub(super) fn source_window_checks(
    read: &ProjectReadSnapshot,
    patch: &ProjectPatch,
) -> Result<Vec<(SourceBinding, SourceSpan)>> {
    let mut checks = Vec::new();
    let mut streams = std::collections::BTreeSet::new();
    for change in &patch.changes {
        let parse_clip = |raw: &Option<String>| -> Result<Clip> {
            let raw = raw.as_deref().ok_or_else(|| {
                domain::invalid("A source-window edit must update an existing clip")
            })?;
            let entity: EntityEnvelope =
                serde_json::from_str(raw).map_err(|error| domain::invalid(error.to_string()))?;
            entity.payload("clip")
        };
        let before = parse_clip(&change.before)?;
        let clip = parse_clip(&change.after)?;
        if clip.source_range.start >= before.source_range.start
            && clip.source_range.end <= before.source_range.end
        {
            continue;
        }
        let bound: SourceBinding = read.entity(&clip.source_id)?.payload("source_binding")?;
        if let SourceBinding::Registered {
            asset_id,
            stream_index,
            ..
        } = &bound
        {
            streams.insert((asset_id.clone(), *stream_index));
            if streams.len() > 8 {
                return Err(domain::limit(
                    "A source-window edit can extend at most eight registered streams",
                ));
            }
            checks.push((bound, clip.source_range));
        }
    }
    Ok(checks)
}

// Probe-declared bounds are additional validation, never a claim of complete decoded coverage.
pub(super) fn validate_declared_source_extent(
    asset: &Asset,
    range: &SourceSpan,
    source: &PlaceSource,
    source_clock: Option<PlaceSourceClock>,
) -> Result<()> {
    let PlaceSource::Registered { stream_index, .. } = source else {
        return Ok(());
    };
    if matches!(source_clock, Some(PlaceSourceClock::AssetRelative)) {
        return validate_asset_relative_place_window(asset, *stream_index, range);
    }
    let Some(details) = asset.probe.stream_details.get(stream_index) else {
        return Ok(());
    };
    let integer = |name: &str| {
        details[name]
            .as_i64()
            .or_else(|| details[name].as_str().and_then(|v| v.parse::<i64>().ok()))
    };
    let Some((numerator, denominator)) = details["time_base"]
        .as_str()
        .and_then(|s| s.split_once('/'))
    else {
        return Ok(());
    };
    let (Ok(numerator), Ok(denominator)) = (numerator.parse::<i64>(), denominator.parse::<i64>())
    else {
        return Ok(());
    };
    let (Some(start), Some(duration)) = (integer("start_pts"), integer("duration_ts")) else {
        return Ok(());
    };
    if duration <= 0 {
        return Ok(());
    }
    let grid = nw_domain::time::Rational::new(numerator, denominator)?;
    if grid <= nw_domain::time::Rational::ZERO {
        return Err(domain::invalid("Declared stream time base is not positive"));
    }
    let start = nw_domain::time::Rational::new(start, 1)?.checked_mul(grid)?;
    let end = start.checked_add(nw_domain::time::Rational::new(duration, 1)?.checked_mul(grid)?)?;
    if range.start < start || range.end > end {
        return Err(domain::invalid(
            "Requested source span exceeds established probe-declared bounds",
        ));
    }
    Ok(())
}

pub(super) fn validate_asset_relative_place_window(
    asset: &Asset,
    index: u32,
    range: &SourceSpan,
) -> Result<()> {
    if range.start < nw_domain::time::Rational::ZERO
        || nw_domain::media::declared_relative_stream_window(asset, index)?
            .is_some_and(|window| range.start < window.start || range.end > window.end)
    {
        return Err(domain::invalid(
            "Requested asset-relative source span exceeds established probe-declared bounds",
        ));
    }
    Ok(())
}
