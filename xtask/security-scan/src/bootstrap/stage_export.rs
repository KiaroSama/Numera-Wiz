//! Validate and publish the already admitted scan bootstrap receipt.
use super::*;

pub fn validate_env_bytes(bytes: &[u8]) -> Result<()> {
    require(
        bytes.len() as u64 <= private::MIB && (bytes.is_empty() || bytes.last() == Some(&b'\n')),
        "SECURITY_BOOTSTRAP_ENV_INVALID",
    )?;
    let text = std::str::from_utf8(bytes).private("SECURITY_BOOTSTRAP_ENV_INVALID")?;
    require(
        !text.lines().any(|line| line.starts_with(KEY)),
        "SECURITY_BOOTSTRAP_ENV_INVALID",
    )
}
pub fn validate_receipt(bytes: &[u8], expected: &Value) -> Result<()> {
    require(
        bytes.len() as u64 <= private::RECORD_LIMIT,
        "SECURITY_BOOTSTRAP_RECEIPT_INVALID",
    )?;
    let _: Value = serde_json::from_slice(bytes).private("SECURITY_BOOTSTRAP_RECEIPT_INVALID")?;
    require(
        serde_json::to_vec(expected).private("SECURITY_BOOTSTRAP_RECEIPT_INVALID")? == bytes,
        "SECURITY_BOOTSTRAP_RECEIPT_INVALID",
    )
}
pub fn export() -> Result<()> {
    let paths = Paths::environment()?;
    let (marker, marker_facts, bytes, origin) = paths.marker()?;
    let host = Host::current()?;
    let local = Instant::now();
    let wall = crate::protocol::unix_millis()?;
    let now = boot_ns()?;
    let end = stage_end(origin)?;
    let exported = evaluate_remaining(origin, end, now, wall)?;
    let local_end = local
        .checked_add(Duration::from_nanos(end - now))
        .ok_or(ScanFailure("SECURITY_DEADLINE"))?;
    let record = json!({"version":1,"run":paths.run,"attempt":paths.attempt,"marker":marker_facts.value(),
        "marker_sha":private::hash(&bytes),"origin":origin,"end":end,"host":host.value(),"exported":exported});
    let record_bytes = serde_json::to_vec(&record).private("SECURITY_BOOTSTRAP_RECEIPT_INVALID")?;
    require(
        record_bytes.len() as u64 <= private::RECORD_LIMIT,
        "SECURITY_BOOTSTRAP_RECEIPT_INVALID",
    )?;
    let env_path = PathBuf::from(
        env::var_os("GITHUB_ENV").ok_or(ScanFailure("SECURITY_BOOTSTRAP_ENV_INVALID"))?,
    );
    require(
        env_path.starts_with(&paths.root) && env_path != paths.root,
        "SECURITY_BOOTSTRAP_ENV_INVALID",
    )?;
    let env_parent = directory(
        env_path
            .parent()
            .ok_or(ScanFailure("SECURITY_BOOTSTRAP_ENV_INVALID"))?,
    )?;
    let env_name = env_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(ScanFailure("SECURITY_BOOTSTRAP_ENV_INVALID"))?;
    let mut env_file = open_file(&env_parent, env_name, OFlags::RDWR | OFlags::APPEND)?;
    let before = facts(&env_file)?;
    before.environment()?;
    let old = read_file(&mut env_file, private::MIB)?;
    validate_env_bytes(&old)?;
    before.unchanged(facts(&env_file)?)?;
    let line = format!("{KEY}={exported}\n");
    require(
        old.len() + line.len() <= private::MIB as usize,
        "SECURITY_BOOTSTRAP_ENV_INVALID",
    )?;
    evaluate_active(end, boot_ns()?, Instant::now() < local_end)?;
    same_directory(&paths.directory, &paths.root)?;
    marker_facts.unchanged(facts(&marker)?)?;
    marker_facts.unchanged(facts(&open_file(
        &paths.directory,
        &paths.marker,
        OFlags::RDONLY,
    )?)?)?;
    let mut receipt = open_file(
        &paths.directory,
        &paths.receipt,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL,
    )?;
    receipt
        .write_all(&record_bytes)
        .private("SECURITY_BOOTSTRAP_RECEIPT_INVALID")?;
    receipt
        .sync_all()
        .private("SECURITY_BOOTSTRAP_RECEIPT_INVALID")?;
    let receipt_facts = facts(&receipt)?;
    receipt_facts.receipt()?;
    require(
        receipt_facts.mode & 0o7777 == 0o600 && receipt_facts.len == record_bytes.len() as u64,
        "SECURITY_BOOTSTRAP_RECEIPT_INVALID",
    )?;
    receipt_facts.unchanged(facts(&open_file(
        &paths.directory,
        &paths.receipt,
        OFlags::RDONLY,
    )?)?)?;
    evaluate_active(end, boot_ns()?, Instant::now() < local_end)?;
    before.unchanged(facts(&env_file)?)?;
    before.unchanged(facts(&open_file(&env_parent, env_name, OFlags::RDONLY)?)?)?;
    env_file
        .write_all(line.as_bytes())
        .private("SECURITY_BOOTSTRAP_ENV_INVALID")?;
    env_file
        .sync_all()
        .private("SECURITY_BOOTSTRAP_ENV_INVALID")?;
    let after = facts(&env_file)?;
    require(
        after.dev == before.dev
            && after.ino == before.ino
            && after.uid == before.uid
            && after.mode == before.mode
            && after.links == before.links
            && after.len == before.len + line.len() as u64,
        "SECURITY_BOOTSTRAP_ENV_INVALID",
    )?;
    after.unchanged(facts(&open_file(&env_parent, env_name, OFlags::RDONLY)?)?)?;
    same_directory(
        &env_parent,
        env_path
            .parent()
            .ok_or(ScanFailure("SECURITY_BOOTSTRAP_ENV_INVALID"))?,
    )?;
    same_directory(&paths.directory, &paths.root)?;
    receipt_facts.unchanged(facts(&receipt)?)?;
    receipt_facts.unchanged(facts(&open_file(
        &paths.directory,
        &paths.receipt,
        OFlags::RDONLY,
    )?)?)?;
    evaluate_active(end, boot_ns()?, Instant::now() < local_end)?;
    eprintln!(
        "{} [INFO] SECURITY_BOOTSTRAP_BUDGET_EXPORTED marker_mode={} env_mode={} owner_valid=true regular=true links_valid=true append=true",
        crate::protocol::unix_millis().unwrap_or(0),
        marker_facts.mode & 0o7777,
        before.mode & 0o7777
    );
    Ok(())
}
