//! Bounded custody of the single reviewed encoder in the isolated packaged test.
use super::{LocalApp, scope_actor, string};
use anyhow::{Context as _, Result, ensure};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fd::OwnedFd,
    fs::{Mode, OFlags, open},
    io::Errno,
    process::{Pid, PidfdFlags, Signal, geteuid, pidfd_open, pidfd_send_signal},
};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use std::{
    ffi::OsStr,
    fs::{self, File, Metadata},
    io::{self, Read},
    os::unix::{ffi::OsStrExt as _, fs::MetadataExt as _},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use tokio::{sync::oneshot, task::JoinHandle, time::timeout};

const COMMAND_LIMIT: usize = 64 * 1024;

pub(super) struct EncoderHold {
    release: Sender<()>,
    stopped: oneshot::Receiver<()>,
    worker: JoinHandle<Result<()>>,
}

impl EncoderHold {
    pub(super) async fn start(
        app: &LocalApp<'_>,
        scope: &str,
        plan: &Value,
        source: &Path,
        output: &Path,
    ) -> Result<Self> {
        let root = app.root.to_owned();
        let package = app.executable.to_owned();
        let actor = scope_actor(&json!({"replay_scope":scope}))?;
        let build = std::env::var("NW_DESKTOP_PORTABLE_SHA256")?;
        let plan = plan.clone();
        let source = source.to_owned();
        let output = output.to_owned();
        let (release, request) = mpsc::channel();
        let (prepared, armed) = oneshot::channel();
        let (observed, stopped) = oneshot::channel();
        let worker = tokio::task::spawn_blocking(move || {
            let admitted = Review::admit(&root, &package, &actor, &build, &plan, &source, &output)?;
            prepared
                .send(())
                .map_err(|_| anyhow::anyhow!("Encoder observer left before submission"))?;
            hold(admitted, &request, observed)
        });
        timeout(Duration::from_secs(8), armed)
            .await?
            .context("The reviewed owner and encoder could not be authenticated")?;
        Ok(Self {
            release,
            stopped,
            worker,
        })
    }

    pub(super) async fn stopped(&mut self) -> Result<()> {
        timeout(Duration::from_secs(27), &mut self.stopped)
            .await?
            .context("The exact reviewed encoder did not enter the stopped state")
    }

    pub(super) async fn release(self) -> Result<()> {
        self.release
            .send(())
            .map_err(|_| anyhow::anyhow!("The owned encoder observer retired before release"))?;
        timeout(Duration::from_secs(4), self.worker).await???;
        Ok(())
    }
}

struct Review {
    owner: i32,
    owner_fd: OwnedFd,
    owner_record: PathBuf,
    owner_meta: Metadata,
    owner_fields: Value,
    helper: PathBuf,
    helper_meta: Metadata,
    source_meta: Metadata,
    _package_file: File,
    _owner_file: File,
    _helper_file: File,
    _source_file: File,
    parent: PathBuf,
    args: Vec<String>,
}

impl Review {
    fn admit(
        root: &Path,
        package: &Path,
        actor: &Value,
        build: &str,
        plan: &Value,
        source: &Path,
        output: &Path,
    ) -> Result<Self> {
        let parent = output.parent().context("Packaged output parent missing")?;
        ensure!(private(root) && private(parent));
        ensure!(source.file_name() == Some(OsStr::new("active-cancel-fixture.mkv")));
        ensure!(output.file_name() == Some(OsStr::new("must-not-publish.mp4")));
        ensure!(
            matches!(output.symlink_metadata(), Err(error) if error.kind() == io::ErrorKind::NotFound)
        );
        ensure!(package.file_name() == Some(OsStr::new("numera-wiz")));
        let package_file = opened(package, Some(0o500))?;
        let package_meta = package_file.metadata()?;
        let runtime = root.join("runtime");
        ensure!(private(&runtime));
        let owner_record = runtime.join("owner.json");
        let (owner_file, owner_meta, owner_fields) = owner_readback(&owner_record)?;
        ensure!(owner_fields["canonical_root"].as_str() == root.to_str());
        ensure!(owner_fields["root_id"] == actor["root"] && owner_fields["build"] == build);
        let owners = matching_owners(root, package, &package_meta)?;
        let [owner] = owners.as_slice() else {
            anyhow::bail!("The packaged owner was not unique")
        };
        let owner = *owner;
        let owner_fd = process_handle(owner)?;
        ensure!(!exited(&owner_fd)? && matching_owners(root, package, &package_meta)? == [owner]);
        let helper = PathBuf::from(string(&plan["ffmpeg"], "path")?);
        let bin = helper
            .parent()
            .context("Embedded helper directory missing")?;
        let profile = bin.parent().context("Embedded component profile missing")?;
        let embedded = root.join("embedded-media");
        ensure!(
            profile.parent() == Some(embedded.as_path())
                && private(&embedded)
                && private(profile)
                && private(bin)
        );
        ensure!(
            profile
                .file_name()
                .and_then(OsStr::to_str)
                .is_some_and(is_digest)
        );
        ensure!(
            bin.file_name() == Some(OsStr::new("bin"))
                && helper.file_name() == Some(OsStr::new("ffmpeg"))
        );
        let mut helper_file = opened(&helper, Some(0o700))?;
        let helper_meta = checked_file(&mut helper_file, string(&plan["ffmpeg"], "sha256")?)?;
        ensure!(helper_meta.len() == string(&plan["ffmpeg"], "bytes")?.parse::<u64>()?);
        let mut source_file = opened(source, None)?;
        let source_meta = checked_file(&mut source_file, string(plan, "source_sha256")?)?;
        let mut args: Vec<String> = serde_json::from_value(plan["argv_template"].clone())?;
        ensure!(args.ends_with(&["-f".into(), "mp4".into(), "@owned_staging@".into()]));
        ensure!(
            args.iter()
                .filter(|arg| arg.as_str() == "@owned_staging@")
                .count()
                == 1
        );
        for pair in [["-i", "fd:"], ["-c:v", "libx264"], ["-preset", "slow"]] {
            ensure!(args.windows(2).any(|candidate| candidate == pair));
        }
        ensure!(args.pop().as_deref() == Some("@owned_staging@"));
        let admitted = Self {
            owner,
            owner_fd,
            owner_record,
            owner_meta,
            owner_fields,
            helper,
            helper_meta,
            source_meta,
            _package_file: package_file,
            _owner_file: owner_file,
            _helper_file: helper_file,
            _source_file: source_file,
            parent: parent.to_owned(),
            args,
        };
        admitted.verify_owner()?;
        Ok(admitted)
    }

    fn verify_owner(&self) -> Result<()> {
        let (_, current, facts) = owner_readback(&self.owner_record)?;
        ensure!(
            !exited(&self.owner_fd)?
                && same_file(&current, &self.owner_meta)
                && facts == self.owner_fields
        );
        Ok(())
    }

    fn matches(&self, process: &Path) -> Option<()> {
        if process.metadata().ok()?.uid() != geteuid().as_raw()
            || !same_file(&process.join("exe").metadata().ok()?, &self.helper_meta)
            || process_status(process)?.0 != self.owner
        {
            return None;
        }
        let raw = read_bounded(&process.join("cmdline"), COMMAND_LIMIT).ok()?;
        let mut arguments = raw.strip_suffix(&[0])?.split(|byte| *byte == 0);
        if arguments.next()? != self.helper.as_os_str().as_bytes() {
            return None;
        }
        let stage = arguments.next_back()?;
        if !arguments.eq(self.args.iter().map(String::as_bytes))
            || !owned_stage(Path::new(OsStr::from_bytes(stage)), &self.parent)
            || !same_file(&process.join("fd/0").metadata().ok()?, &self.source_meta)
        {
            return None;
        }
        Some(())
    }
}

fn opened(path: &Path, mode: Option<u32>) -> Result<File> {
    ensure!(path.is_absolute() && path.canonicalize()? == path);
    let file = File::from(open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )?);
    let meta = file.metadata()?;
    ensure!(meta.is_file() && meta.uid() == geteuid().as_raw() && meta.nlink() == 1);
    ensure!(mode.is_none_or(|mode| meta.mode() & 0o777 == mode));
    Ok(file)
}

fn checked_file(file: &mut File, digest: &str) -> Result<Metadata> {
    let meta = file.metadata()?;
    let mut hash = Sha256::new();
    let mut bytes = 0u64;
    let mut buffer = [0u8; 8192];
    loop {
        let size = file.read(&mut buffer)?;
        if size == 0 {
            break;
        }
        hash.update(&buffer[..size]);
        bytes += size as u64;
        ensure!(bytes <= meta.len());
    }
    ensure!(bytes == meta.len() && hex::encode(hash.finalize()) == digest);
    Ok(meta)
}

fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn private(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|meta| {
        meta.is_dir() && meta.uid() == geteuid().as_raw() && meta.mode() & 0o777 == 0o700
    }) && path.canonicalize().is_ok_and(|resolved| resolved == path)
}

fn same_file(left: &Metadata, right: &Metadata) -> bool {
    left.dev() == right.dev() && left.ino() == right.ino()
}

fn owner_readback(path: &Path) -> Result<(File, Metadata, Value)> {
    let file = opened(path, Some(0o600))?;
    let meta = file.metadata()?;
    let raw = bounded(&file, 16384)?;
    let row = nw_domain::commands::decode_json(&raw)?;
    for key in ["root_id", "epoch"] {
        ensure!(uuid::Uuid::parse_str(string(&row, key)?).is_ok());
    }
    for key in ["build", "registry"] {
        ensure!(is_digest(string(&row, key)?));
    }
    Ok((
        file,
        meta,
        json!({"canonical_root":row["canonical_root"],"root_id":row["root_id"],"epoch":row["epoch"],"build":row["build"],"registry":row["registry"]}),
    ))
}

fn processes() -> Result<impl Iterator<Item = (i32, PathBuf)>> {
    Ok(fs::read_dir("/proc")?.filter_map(|entry| {
        let entry = entry.ok()?;
        let id = entry.file_name().to_str()?.parse::<i32>().ok()?;
        (id > 0).then(|| (id, entry.path()))
    }))
}

fn matching_owners(root: &Path, package: &Path, expected: &Metadata) -> Result<Vec<i32>> {
    let wanted = [
        package.as_os_str().as_bytes(),
        b"--data-dir",
        root.as_os_str().as_bytes(),
        b"__owner",
    ];
    Ok(processes()?
        .filter_map(|(id, process)| {
            if process.metadata().ok()?.uid() != geteuid().as_raw()
                || !same_file(&process.join("exe").metadata().ok()?, expected)
            {
                return None;
            }
            let args = read_bounded(&process.join("cmdline"), COMMAND_LIMIT).ok()?;
            args.strip_suffix(&[0])?
                .split(|byte| *byte == 0)
                .eq(wanted)
                .then_some(id)
        })
        .take(2)
        .collect())
}

fn bounded(file: impl Read, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(max as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= max);
    Ok(bytes)
}

fn read_bounded(path: &Path, max: usize) -> Result<Vec<u8>> {
    bounded(File::open(path)?, max)
}

fn process_status(process: &Path) -> Option<(i32, u8)> {
    let status = String::from_utf8(read_bounded(&process.join("status"), 16384).ok()?).ok()?;
    let ppid = status
        .lines()
        .find_map(|line| line.strip_prefix("PPid:"))?
        .trim()
        .parse()
        .ok()?;
    let state = status
        .lines()
        .find_map(|line| line.strip_prefix("State:"))?
        .trim()
        .bytes()
        .next()?;
    Some((ppid, state))
}

fn owned_stage(path: &Path, parent: &Path) -> bool {
    let Some(folder) = path.parent() else {
        return false;
    };
    path.file_name() == Some(OsStr::new("payload.mkv"))
        && folder.parent() == Some(parent)
        && folder
            .file_name()
            .and_then(OsStr::to_str)
            .and_then(|name| name.strip_prefix(".numera-job-"))
            .is_some_and(|id| {
                uuid::Uuid::parse_str(id).is_ok_and(|parsed| parsed.to_string() == id)
            })
        && private(folder)
        && path.symlink_metadata().is_ok_and(|meta| {
            meta.is_file() && meta.uid() == geteuid().as_raw() && meta.nlink() == 1
        })
}

fn process_handle(id: i32) -> Result<OwnedFd> {
    Ok(pidfd_open(
        Pid::from_raw(id).context("The reviewed child PID is invalid")?,
        PidfdFlags::empty(),
    )?)
}

fn exited(handle: &OwnedFd) -> Result<bool> {
    let mut pollfd = [PollFd::new(handle, PollFlags::IN)];
    Ok(poll(
        &mut pollfd,
        Some(&Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        }),
    )? != 0)
}

struct Paused {
    handle: OwnedFd,
    active: bool,
}

impl Paused {
    fn continue_process(&mut self) -> Result<()> {
        match pidfd_send_signal(&self.handle, Signal::CONT) {
            Ok(()) | Err(Errno::SRCH) => {
                self.active = false;
                Ok(())
            }
            Err(error) => Err(error.into()),
        }
    }
}

impl Drop for Paused {
    fn drop(&mut self) {
        if self.active {
            let _ = self.continue_process();
        }
    }
}

fn hold(review: Review, release: &Receiver<()>, observed: oneshot::Sender<()>) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(26);
    while Instant::now() < deadline && release.try_recv() == Err(mpsc::TryRecvError::Empty) {
        ensure!(!exited(&review.owner_fd)?);
        let mut matched = processes()?.filter(|(_, path)| review.matches(path).is_some());
        if let Some((id, process)) = matched.next() {
            ensure!(matched.next().is_none());
            let fd = match process_handle(id) {
                Ok(fd) => fd,
                Err(error) if error.downcast_ref::<Errno>() == Some(&Errno::SRCH) => continue,
                Err(error) => return Err(error),
            };
            if exited(&fd)? || review.matches(&process).is_none() {
                continue;
            }
            review.verify_owner()?;
            let (_, state) =
                process_status(&process).context("Read the exact reviewed child state")?;
            ensure!(!matches!(state, b'T' | b't'));
            let mut paused = Paused {
                handle: fd,
                active: true,
            };
            pidfd_send_signal(&paused.handle, Signal::STOP)?;
            let stopped = Instant::now() + Duration::from_secs(2);
            while Instant::now() < stopped && !exited(&paused.handle)? {
                if process_status(&process).is_some_and(|(_, state)| state == b'T') {
                    review.verify_owner()?;
                    observed
                        .send(())
                        .map_err(|_| anyhow::anyhow!("Cancellation observer closed"))?;
                    release
                        .recv_timeout(Duration::from_secs(35))
                        .context("The encoder hold closed or expired")?;
                    return paused.continue_process();
                }
                thread::sleep(Duration::from_millis(5));
            }
            anyhow::bail!("The exact reviewed encoder exited or failed to stop")
        }
        thread::sleep(Duration::from_millis(5));
    }
    anyhow::bail!("The exact reviewed encoder was not observed in time")
}
