//! Exercise the existing bounded archive policy fixtures.
use super::*;

fn archive(entries: &[(&str, u8, &[u8])], deadline: Deadline) -> Result<Vec<u8>> {
    let mut builder = tar::Builder::new(Vec::new());
    for (path, kind, bytes) in entries {
        deadline.check()?;
        let mut header = tar::Header::new_ustar();
        header.set_path(path).private("SECURITY_FIXTURE_ARCHIVE")?;
        header.set_entry_type(tar::EntryType::new(*kind));
        header.set_mode(0o700);
        header.set_size(bytes.len() as u64);
        header.set_cksum();
        builder
            .append(&header, Cursor::new(bytes))
            .private("SECURITY_FIXTURE_ARCHIVE")?;
    }
    let bytes = builder.into_inner().private("SECURITY_FIXTURE_ARCHIVE")?;
    gzip(&bytes, deadline)
}
fn gzip(bytes: &[u8], deadline: Deadline) -> Result<Vec<u8>> {
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    for chunk in bytes.chunks(64 * 1024) {
        deadline.check()?;
        gzip.write_all(chunk).private("SECURITY_FIXTURE_ARCHIVE")?;
    }
    let result = gzip.finish().private("SECURITY_FIXTURE_ARCHIVE")?;
    deadline.check()?;
    Ok(result)
}
pub(super) fn archives(deadline: Deadline) -> Result<()> {
    let good = archive(
        &[("gitleaks", b'0', b"synthetic executable bytes")],
        deadline,
    )?;
    require(
        assets::inspect_archive(&good, deadline)? == b"synthetic executable bytes"
            && assets::verify_pinned(&good, deadline).is_err(),
        "SECURITY_MOCK_ARCHIVE_PIN",
    )?;
    for entries in [
        vec![("other", b'0', b"missing".as_slice())],
        vec![("gitleaks", b'0', b"".as_slice())],
        vec![
            ("gitleaks", b'0', b"a".as_slice()),
            ("gitleaks", b'0', b"b".as_slice()),
        ],
        vec![
            ("gitleaks", b'0', b"a".as_slice()),
            ("link", b'2', b"".as_slice()),
        ],
        vec![
            ("gitleaks", b'0', b"a".as_slice()),
            ("sparse", b'S', b"".as_slice()),
        ],
        vec![
            ("gitleaks", b'0', b"a".as_slice()),
            ("metadata", b'x', b"".as_slice()),
        ],
    ] {
        require(
            assets::inspect_archive(&archive(&entries, deadline)?, deadline).is_err(),
            "SECURITY_MOCK_ARCHIVE_ACCEPTED",
        )?;
    }
    // Mutate a library-built header, then recompute checksum through the library.
    for invalid in ["../escape", "/absolute", "a/./b", "a//b", "bad\\path", ""] {
        let mut header = tar::Header::new_ustar();
        header
            .set_path("gitleaks")
            .private("SECURITY_FIXTURE_ARCHIVE")?;
        header.set_entry_type(tar::EntryType::Regular);
        header.set_size(1);
        header.set_mode(0o700);
        let raw = header.as_mut_bytes();
        raw[..100].fill(0);
        raw[..invalid.len()].copy_from_slice(invalid.as_bytes());
        header.set_cksum();
        let mut raw = header.as_bytes().to_vec();
        raw.push(b'x');
        raw.resize(2048, 0);
        require(
            assets::inspect_archive(&gzip(&raw, deadline)?, deadline).is_err(),
            "SECURITY_MOCK_ARCHIVE_PATH_ACCEPTED",
        )?;
    }
    let names = (0..129).map(|i| format!("member{i}")).collect::<Vec<_>>();
    let mut many = names
        .iter()
        .map(|n| (n.as_str(), b'0', b"a".as_slice()))
        .collect::<Vec<_>>();
    many[0].0 = "gitleaks";
    require(
        assets::inspect_archive(&archive(&many, deadline)?, deadline)
            == Err(ScanFailure("SECURITY_ARCHIVE_MEMBER_LIMIT")),
        "SECURITY_MOCK_ARCHIVE_COUNT_ACCEPTED",
    )?;
    let mut bad_gzip = good.clone();
    bad_gzip.push(b'x');
    require(
        assets::inspect_archive(&bad_gzip, deadline).is_err(),
        "SECURITY_MOCK_ARCHIVE_TAIL_ACCEPTED",
    )?;
    for (size, kind, expected) in [
        (
            128 * private::MIB + 1,
            b'0',
            "SECURITY_ARCHIVE_EXECUTABLE_INVALID",
        ),
        (1, b'1', "SECURITY_ARCHIVE_TYPE_INVALID"),
        (1, b'6', "SECURITY_ARCHIVE_TYPE_INVALID"),
    ] {
        let mut header = tar::Header::new_ustar();
        header
            .set_path("gitleaks")
            .private("SECURITY_FIXTURE_ARCHIVE")?;
        header.set_entry_type(tar::EntryType::new(kind));
        header.set_size(size);
        header.set_mode(0o700);
        header.set_cksum();
        require(
            assets::inspect_archive(&gzip(header.as_bytes(), deadline)?, deadline)
                == Err(ScanFailure(expected)),
            "SECURITY_MOCK_EXECUTABLE_SIZE_TYPE_ACCEPTED",
        )?;
    }
    let deep = "a/".repeat(16) + "gitleaks";
    require(
        assets::inspect_archive(&archive(&[(&deep, b'0', b"x")], deadline)?, deadline)
            == Err(ScanFailure("SECURITY_ARCHIVE_PATH_INVALID")),
        "SECURITY_MOCK_PATH_DEPTH_ACCEPTED",
    )?;
    require(
        assets::inspect_archive(&vec![0; (64 * private::MIB + 1) as usize], deadline)
            == Err(ScanFailure("SECURITY_ARCHIVE_OVERSIZE")),
        "SECURITY_MOCK_DOWNLOAD_SIZE_ACCEPTED",
    )?;
    let mut inflated = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let block = [0; 64 * 1024];
    for _ in 0..4097 {
        deadline.check()?;
        inflated
            .write_all(&block)
            .private("SECURITY_FIXTURE_ARCHIVE")?;
    }
    require(
        assets::inspect_archive(
            &inflated.finish().private("SECURITY_FIXTURE_ARCHIVE")?,
            deadline,
        ) == Err(ScanFailure("SECURITY_ARCHIVE_OVERSIZE")),
        "SECURITY_MOCK_DECODED_LIMIT_ACCEPTED",
    )?;
    assets::verify_version(Some(0), b"8.30.1\n", true)?;
    for (status, bytes, quiet) in [
        (Some(0), b"8.30.0\n".as_slice(), true),
        (Some(2), b"8.30.1".as_slice(), true),
        (Some(0), b"8.30.1".as_slice(), false),
        (Some(0), b"8.30.1\nextra".as_slice(), true),
    ] {
        require(
            assets::verify_version(status, bytes, quiet).is_err(),
            "SECURITY_MOCK_VERSION_ACCEPTED",
        )?;
    }
    Ok(())
}
