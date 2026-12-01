//! Verify the public typed bin rename command's envelope.
use super::*;
use clap::Parser;

pub(super) fn exercise(id: &str) {
    let args = crate::Args::try_parse_from([
        "numera-wiz",
        "bins",
        "rename",
        "--project",
        id,
        "--expected-revision",
        "4",
        "--bin",
        id,
        "--name",
        "Édit selects",
        "--replay-scope",
        "scope-id",
        "--idempotency-key",
        "rename-bin",
    ])
    .unwrap();
    let Some(crate::Mode::Bins { command }) = args.command else {
        panic!("Expected the typed bins CLI");
    };
    let rename = prepare(Command::Bins(command)).unwrap();
    assert_eq!(rename.command.id, nw_domain::projects::BIN_UPDATE);
    assert_eq!(rename.project.as_ref().unwrap().id, id);
    assert_eq!(
        rename.project.unwrap().expected_revision.as_deref(),
        Some("4")
    );
    assert_eq!(rename.params, json!({"bin_id":id,"name":"Édit selects"}));
    assert_eq!(rename.idempotency_key.as_deref(), Some("rename-bin"));
}
