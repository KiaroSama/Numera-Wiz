//! Check static authority and command discovery across identities.
use super::tests::catalog_fields;
use super::*;

pub(super) fn project_authorization_requirements_are_static() {
    let listed = CommandService.dispatch(
        Principal::DiscoveryAgent,
        Request::query("commands.list", serde_json::json!({})),
    );
    assert!(listed.ok && listed.error.is_none() && listed.receipt_id.is_none());
    let result = listed.result.as_ref().unwrap();
    assert!(
        result.get("authorization").is_none(),
        "R2_PURE_DISCOVERY_HAS_CALLER"
    );
    let family: std::collections::BTreeSet<_> =
        crate::schema_validation::COMMANDS.into_iter().collect();
    let vocabulary = [
        "current_policy",
        "project_context",
        "project_rights",
        "request_parameters",
        "expected_revision",
        "writer_lease",
        "affected_scope",
        "history_state",
        "source_object_rights",
        "source_path_and_identity",
    ];
    let mut seen_family = std::collections::BTreeSet::new();
    let mut count = 0;
    for query in [
        "timeline.render",
        "timeline.preview_frame",
        nw_domain::gif_export::COMMAND,
        nw_domain::projects::source_timecode::COMMAND,
        nw_domain::projects::source_availability::COMMAND,
        nw_domain::projects::marker_csv::COMMAND,
        nw_domain::projects::marker_navigation::COMMAND,
        nw_domain::projects::gap_navigation::COMMAND,
        nw_domain::scopes::COMMAND,
        nw_domain::scopes::STATISTICS_COMMAND,
        nw_domain::preview::PROGRAM_SEGMENT_COMMAND,
        nw_domain::preview::PROGRAM_PLAYBACK_COMMAND,
    ] {
        assert_eq!(
            result["commands"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|row| row["id"] == query)
                .count(),
            1
        );
    }
    for row in result["commands"].as_array().unwrap() {
        let id = row["id"].as_str().unwrap();
        if id == nw_domain::projects::add_edit::COMMAND {
            assert_eq!(row["project_context"], "required_write");
            let schema = CommandService.dispatch(
                Principal::DiscoveryAgent,
                Request::query("commands.schema", serde_json::json!({"id":id})),
            );
            assert!(schema.ok);
            assert_eq!(schema.result.unwrap()["project_context"], "required_write");
        }
        assert!(row.get("authorization").is_none() && row.get("policy_revision").is_none());
        assert!(row.get("current_read").is_none() && row.get("current_edit").is_none());
        if matches!(
            id,
            "timeline.render"
                | "timeline.preview_frame"
                | nw_domain::projects::asset_query::COMMAND
                | nw_domain::projects::package_plan::COMMAND
                | nw_domain::viewport::OPEN
                | nw_domain::projects::notes::GET
                | nw_domain::projects::asset_log::INSPECT
                | nw_domain::projects::relink::REVIEW
                | nw_domain::projects::captions::EXPORT
                | nw_domain::projects::captions::EXPORT_VTT
                | nw_domain::projects::clipboard::COPY
                | nw_domain::projects::through_edits::COMMAND
                | nw_domain::projects::reverse_match::COMMAND
                | nw_domain::projects::frame_match::COMMAND
                | nw_domain::projects::source_timecode::COMMAND
                | nw_domain::projects::source_availability::COMMAND
                | nw_domain::projects::marker_csv::COMMAND
                | nw_domain::projects::marker_navigation::COMMAND
                | nw_domain::projects::gap_navigation::COMMAND
                | nw_domain::gif_export::COMMAND
                | nw_domain::preview::FRAME_EXPORT_COMMAND
                | nw_domain::scopes::COMMAND
                | nw_domain::scopes::STATISTICS_COMMAND
                | nw_domain::preview::PROGRAM_SEGMENT_COMMAND
                | nw_domain::preview::PROGRAM_PLAYBACK_COMMAND
                | "timeline.render_mixed"
                | nw_domain::projects::mix_peak::COMMAND
                | "markers.wave_projection"
                | "interchange.edl.export"
                | "interchange.fcp7.export"
                | "interchange.fcpxml.export"
                | "interchange.aaf.export"
                | "interchange.omf.export"
                | "interchange.otio.export"
        ) {
            let requirement = &row["authorization_requirements"];
            assert_eq!(requirement["schema_version"], 1);
            assert_eq!(requirement["command_id"], id);
            assert_eq!(requirement["project_action"], "read");
            let mut gates = vec![
                "current_policy",
                "project_context",
                "project_rights",
                "request_parameters",
            ];
            if id != nw_domain::projects::asset_query::COMMAND {
                gates.extend(["expected_revision", "affected_scope"]);
            }
            if matches!(
                id,
                "timeline.preview_frame"
                    | nw_domain::projects::package_plan::COMMAND
                    | nw_domain::projects::asset_log::INSPECT
                    | nw_domain::projects::relink::REVIEW
                    | nw_domain::projects::reverse_match::COMMAND
                    | nw_domain::projects::frame_match::COMMAND
                    | nw_domain::projects::source_timecode::COMMAND
                    | nw_domain::projects::source_availability::COMMAND
                    | nw_domain::gif_export::COMMAND
                    | nw_domain::preview::FRAME_EXPORT_COMMAND
                    | nw_domain::scopes::COMMAND
                    | nw_domain::scopes::STATISTICS_COMMAND
                    | "interchange.aaf.export"
                    | "interchange.omf.export"
                    | nw_domain::preview::PROGRAM_SEGMENT_COMMAND
                    | "timeline.render_mixed"
                    | nw_domain::projects::mix_peak::COMMAND
                    | "markers.wave_projection"
            ) {
                gates.extend(["source_object_rights", "source_path_and_identity"]);
            }
            assert_eq!(requirement["request_gates"], serde_json::json!(gates));
            let schema = CommandService.dispatch(
                Principal::DiscoveryAgent,
                Request::query("commands.schema", serde_json::json!({"id":id})),
            );
            assert!(schema.ok);
            assert_eq!(&catalog_fields(&schema.result.unwrap()), row);
            continue;
        }
        if matches!(
            id,
            "bins.add"
                | nw_domain::projects::BIN_UPDATE
                | nw_domain::projects::clip_rename::COMMAND
                | nw_domain::projects::notes::UPDATE
                | nw_domain::projects::asset_log::UPDATE
                | nw_domain::projects::asset_labels::UPDATE
                | nw_domain::projects::source_timecode::UPDATE
                | nw_domain::projects::relink::APPLY
                | nw_domain::projects::captions::UPDATE
                | nw_domain::projects::captions::SPLIT
                | nw_domain::projects::captions::RETIME
                | nw_domain::projects::captions::MERGE
                | nw_domain::projects::captions::REMOVE
                | nw_domain::projects::captions::ADD
                | nw_domain::projects::captions::MOVE
                | "clips.place_patched"
                | nw_domain::projects::import_place::COMMAND
                | nw_domain::projects::clipboard::DUPLICATE
                | "markers.place"
                | nw_domain::projects::MARKER_UPDATE
                | "markers.remove"
                | nw_domain::scene_analysis::APPLY_COMMAND
                | nw_domain::scene_analysis::PLACE_COMMAND
                | nw_domain::projects::clipboard::APPLY_PICTURE_ATTRIBUTES
                | "effects.add"
                | "effects.update"
                | "effects.remove"
                | nw_domain::projects::transitions::ADD
                | nw_domain::projects::transitions::REMOVE
                | "clips.trim"
                | "clips.slip"
                | "clips.roll"
                | "clips.slide"
                | "clips.set_locked"
                | nw_domain::projects::clip_participation::COMMAND
                | "tracks.set_enabled"
                | "tracks.set_locked"
                | nw_domain::projects::track_remove::COMMAND
                | "timeline.remove_gap"
                | nw_domain::projects::add_edit::COMMAND
                | "mixer.set_track_gain"
                | nw_domain::projects::clip_gain::COMMAND
                | "clips.join_through_edit"
                | nw_domain::projects::through_edits::JOIN
                | nw_domain::projects::subsequence::COMMAND
                | "interchange.edl.import"
                | "interchange.fcp7.import"
                | "interchange.fcpxml.import"
                | "interchange.aaf.import"
                | "interchange.omf.import"
                | "interchange.otio.import"
        ) {
            let requirement = &row["authorization_requirements"];
            assert_eq!(requirement["command_id"], id);
            assert_eq!(requirement["project_action"], "edit");
            let mut gates = vec![
                "current_policy",
                "project_context",
                "project_rights",
                "request_parameters",
                "expected_revision",
                "writer_lease",
                "affected_scope",
            ];
            if matches!(
                id,
                "clips.slip"
                    | "clips.roll"
                    | "clips.slide"
                    | "clips.place_patched"
                    | nw_domain::projects::asset_log::UPDATE
                    | nw_domain::projects::source_timecode::UPDATE
                    | nw_domain::projects::relink::APPLY
                    | nw_domain::projects::import_place::COMMAND
                    | nw_domain::scene_analysis::APPLY_COMMAND
                    | nw_domain::scene_analysis::PLACE_COMMAND
                    | "interchange.edl.import"
                    | "interchange.fcp7.import"
                    | "interchange.fcpxml.import"
                    | "interchange.aaf.import"
                    | "interchange.omf.import"
                    | "interchange.otio.import"
            ) {
                gates.extend(["source_object_rights", "source_path_and_identity"]);
            }
            assert_eq!(requirement["request_gates"], serde_json::json!(gates));
            let schema = CommandService.dispatch(
                Principal::DiscoveryAgent,
                Request::query("commands.schema", serde_json::json!({"id":id})),
            );
            assert!(schema.ok);
            assert_eq!(&catalog_fields(&schema.result.unwrap()), row);
            continue;
        }
        if !family.contains(id) {
            assert!(
                row.get("authorization_requirements").is_none(),
                "R2_UNRELATED_REQUIREMENTS: {id}"
            );
            continue;
        }
        count += 1;
        assert!(seen_family.insert(id), "R2_DUPLICATE_FAMILY_COMMAND: {id}");
        let requirement = &row["authorization_requirements"];
        assert_eq!(requirement.as_object().unwrap().len(), 4);
        assert_eq!(requirement["schema_version"], 1);
        assert_eq!(requirement["command_id"], id);
        let expected_action = match id {
            "projects.create" | "projects.list" => serde_json::Value::Null,
            "projects.inspect" | "sequences.inspect" => serde_json::json!("read"),
            _ => serde_json::json!("edit"),
        };
        assert!(requirement["project_action"] == expected_action);
        let gates = requirement["request_gates"].as_array().unwrap();
        assert!(gates.len() <= 10);
        let positions: Vec<_> = gates
            .iter()
            .map(|gate| {
                vocabulary
                    .iter()
                    .position(|known| gate.as_str() == Some(*known))
                    .expect("R2_STATIC_UNKNOWN_GATE")
            })
            .collect();
        assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(
            gates.contains(&serde_json::json!("current_policy"))
                && gates.contains(&serde_json::json!("request_parameters"))
        );
        let exact = match id {
            "projects.create" => Some(serde_json::json!([
                "current_policy",
                "request_parameters",
                "writer_lease"
            ])),
            "projects.list" => Some(serde_json::json!([
                "current_policy",
                "project_rights",
                "request_parameters"
            ])),
            "clips.link" | "clips.unlink" => Some(serde_json::json!([
                "current_policy",
                "project_context",
                "project_rights",
                "request_parameters",
                "expected_revision",
                "writer_lease",
                "affected_scope"
            ])),
            _ => None,
        };
        if let Some(exact) = exact {
            assert!(requirement["request_gates"] == exact);
        }
        let schema = CommandService.dispatch(
            Principal::DiscoveryAgent,
            Request::query("commands.schema", serde_json::json!({"id":id})),
        );
        assert!(schema.ok);
        assert_eq!(&catalog_fields(&schema.result.unwrap()), row);
    }
    assert_eq!(count, 13);
    assert_eq!(seen_family, family);
    let local = CommandService.dispatch(
        Principal::LocalUser,
        Request::query("commands.list", serde_json::json!({})),
    );
    assert!(
        local.ok && local.result.as_ref() == listed.result.as_ref(),
        "R2_PURE_PRINCIPAL_CHANGES_STATIC_DISCOVERY"
    );
}
