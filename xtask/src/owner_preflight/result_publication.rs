//! Publish the complete protected import as one no-clobber directory.

use anyhow::Result;
use serde_json::Value;
use std::path::Path;

#[cfg(target_os = "linux")]
pub(super) use linux::{publish, self_check};

#[cfg(not(target_os = "linux"))]
pub(super) fn publish(_: &Path, _: &[(&str, &Value)]) -> Result<()> {
    anyhow::bail!("Protected owner evidence import requires Linux")
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{Path, Result, Value};
    use anyhow::{Context, ensure};
    use rustix::fs::{self, AtFlags, Mode, OFlags, RenameFlags};
    use std::{fs::File, io::Write};
    use uuid::Uuid;

    const OPEN_DIRECTORY: OFlags = OFlags::RDONLY
        .union(OFlags::DIRECTORY)
        .union(OFlags::NOFOLLOW)
        .union(OFlags::CLOEXEC);
    const RESULT: &str = "result";

    pub(in crate::owner_preflight) fn publish(
        work: &Path,
        receipts: &[(&str, &Value)],
    ) -> Result<()> {
        let root = fs::open(work, OPEN_DIRECTORY, Mode::empty())?;
        let metadata = fs::fstat(&root)?;
        ensure!(
            metadata.st_uid == rustix::process::geteuid().as_raw() && metadata.st_mode & 0o022 == 0,
            "Owner receipt staging must be owned by the importer and exclude other writers"
        );
        let name = format!(".owner-result-{}", Uuid::new_v4().simple());
        fs::mkdirat(&root, name.as_str(), Mode::RUSR | Mode::WUSR | Mode::XUSR)?;
        let staged = match fs::openat(&root, name.as_str(), OPEN_DIRECTORY, Mode::empty()) {
            Ok(staged) => staged,
            Err(error) => {
                let _ = fs::unlinkat(&root, name.as_str(), AtFlags::REMOVEDIR);
                return Err(error).context("Open the private owner receipt stage");
            }
        };
        let mut created = Vec::with_capacity(receipts.len());
        let result = (|| -> Result<()> {
            for &(name, value) in receipts {
                let file = fs::openat(
                    &staged,
                    name,
                    OFlags::WRONLY
                        | OFlags::CREATE
                        | OFlags::EXCL
                        | OFlags::NOFOLLOW
                        | OFlags::CLOEXEC,
                    Mode::RUSR | Mode::WUSR,
                )?;
                created.push(name);
                let mut file = File::from(file);
                serde_json::to_writer_pretty(&mut file, value)?;
                file.write_all(b"\n")?;
                file.sync_all()?;
            }
            fs::fsync(&staged)?;
            fs::renameat_with(&root, name.as_str(), &root, RESULT, RenameFlags::NOREPLACE)?;
            Ok(())
        })();
        if result.is_err() {
            for name in created {
                let _ = fs::unlinkat(&staged, name, AtFlags::empty());
            }
            let _ = fs::unlinkat(&root, name.as_str(), AtFlags::REMOVEDIR);
        }
        result.context("Publish the complete owner receipt directory")
    }

    pub(in crate::owner_preflight) fn self_check() -> Result<()> {
        use serde_json::json;
        use std::{env, fs, os::unix::fs::DirBuilderExt};

        let root = env::temp_dir().join(format!("numera-owner-import-check-{}", Uuid::new_v4()));
        fs::DirBuilder::new().mode(0o700).create(&root)?;
        let result = (|| -> Result<()> {
            let first = json!({"verified": true});
            let second = json!({"release_qualified": false});
            let receipts = [("first.json", &first), ("second.json", &second)];
            ensure!(
                publish(&root, &[("first.json", &first), ("first.json", &second)]).is_err()
                    && root.read_dir()?.next().is_none(),
                "A later receipt write failure left partially published or staged results"
            );
            let output = root.join(RESULT);
            fs::create_dir(&output)?;
            ensure!(
                publish(&root, &receipts).is_err()
                    && output.read_dir()?.next().is_none()
                    && root.read_dir()?.count() == 1,
                "A receipt import replaced a pre-existing empty result or left staging behind"
            );
            fs::remove_dir(&output)?;
            publish(&root, &receipts)?;
            ensure!(
                output.read_dir()?.count() == receipts.len()
                    && root.read_dir()?.count() == 1
                    && publish(&root, &[("first.json", &second)]).is_err()
                    && serde_json::from_slice::<Value>(&fs::read(output.join("first.json"))?)?
                        == first
                    && serde_json::from_slice::<Value>(&fs::read(output.join("second.json"))?)?
                        == second,
                "A retry failed to publish every receipt or replaced the already published result"
            );
            Ok(())
        })();
        let cleanup = fs::remove_dir_all(root);
        result?;
        cleanup?;
        Ok(())
    }
}
