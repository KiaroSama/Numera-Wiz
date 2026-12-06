//! Exercise the existing protected process deadline and fault fixtures.
use super::*;

impl Fixture {
    fn child(&self, mode: &str) -> Result<Command> {
        let mut command = Command::new(env::current_exe().private("SECURITY_FIXTURE_IO")?);
        private::controlled(&mut command, &self.root);
        command.env(
            "NW_SECURITY_FIXTURE_DEADLINE",
            serde_json::to_string(&self.deadline.value()).private("SECURITY_FIXTURE_IO")?,
        );
        command
            .current_dir(&self.root)
            .args(["--fixture-child", mode])
            .arg(&self.root);
        Ok(command)
    }
    pub(super) fn process_cases(&self) -> Result<()> {
        for mode in ["tree-exit", "tree-detach", "nested", "race", "proxy-dies"] {
            let root = self.root.join(mode);
            private::directory(&root)?;
            let mut command = Command::new(env::current_exe().private("SECURITY_FIXTURE_IO")?);
            private::controlled(&mut command, &root);
            command.env(
                "NW_SECURITY_FIXTURE_DEADLINE",
                serde_json::to_string(&self.deadline.value()).private("SECURITY_FIXTURE_IO")?,
            );
            command.args(["--fixture-child", mode]).arg(&root);
            let result = process::run(
                &mut command,
                Options::command(Duration::from_secs(3), self.deadline),
                || {
                    if mode != "tree-exit"
                        && root
                            .join("tree-ready")
                            .try_exists()
                            .private("SECURITY_FIXTURE_IO")?
                    {
                        Err(ScanFailure("SECURITY_FIXTURE_TERMINATE_READY_TREE"))
                    } else {
                        Ok(())
                    }
                },
            )?;
            require(
                result.adopted > 0
                    && result.reaped >= 2
                    && result.failure.is_some()
                    && result.cleanup_elapsed <= process::GRACE,
                "SECURITY_ADOPTION_NOT_PROVEN",
            )?;
            result.barrier.recheck()?;
            if mode == "proxy-dies" {
                require(
                    result.status.is_none()
                        && root.join("proxy-started").is_file()
                        && !root.join("proxy-completed").exists(),
                    "SECURITY_SYNTHETIC_PROXY_DEATH_NOT_PROVEN",
                )?;
            }
        }
        diagnostic("INFO", "SECURITY_ACTUAL_DESCENDANT_ADOPTION_PASS");
        diagnostic("INFO", "SECURITY_SYNTHETIC_PROXY_DEATH_INCOMPLETE_PASS");
        let pressure = process::run(
            &mut self.child("pressure")?,
            Options::command(Duration::from_secs(3), self.deadline),
            || Ok(()),
        )?;
        require(
            pressure.failure.is_some()
                && (pressure.stdout.overflow || pressure.stderr.overflow)
                && pressure.stdout.bytes.len() <= private::CAPTURE_LIMIT
                && pressure.stderr.bytes.len() <= private::CAPTURE_LIMIT,
            "SECURITY_CAPTURE_PRESSURE_NOT_PROVEN",
        )?;
        let panic_payload = synthetic_secret()?;
        let panic = process::run(
            &mut self.child("sleep")?,
            Options::command(Duration::from_secs(2), self.deadline),
            || {
                std::panic::panic_any(panic_payload.clone());
            },
        )?;
        require(
            panic.failure == Some(ScanFailure("SECURITY_CHILD_PANIC")) && panic.reaped > 0,
            "SECURITY_PANIC_CLEANUP_NOT_PROVEN",
        )?;
        for mode in ["cancel", "cancel-int", "unrelated"] {
            let result = process::run(
                &mut self.child(mode)?,
                Options::command(Duration::from_secs(8), self.deadline),
                || Ok(()),
            )?;
            result.successful()?;
            require(
                result.stdout.bytes == b"FIXTURE_CONTROL_PASS\n",
                "SECURITY_PROCESS_ORACLE_FAILED",
            )?;
        }
        diagnostic(
            "INFO",
            "SECURITY_ACTUAL_CANCEL_PANIC_PRESSURE_UNRELATED_PASS",
        );
        self.fault_cases()?;
        let utility =
            fs::canonicalize("/usr/bin/env").private("SECURITY_FIXTURE_UTILITY_INVALID")?;
        let mut version = Command::new(&utility);
        private::controlled(&mut version, &self.root);
        version.env(
            "NW_SECURITY_FIXTURE_DEADLINE",
            serde_json::to_string(&self.deadline.value()).private("SECURITY_FIXTURE_IO")?,
        );
        version.arg("--version");
        let result = process::run(
            &mut version,
            Options::command(Duration::from_secs(15), self.deadline),
            || Ok(()),
        )?;
        result.successful()?;
        let output = std::str::from_utf8(&result.stdout.bytes)
            .private("SECURITY_FIXTURE_UTILITY_INVALID")?;
        let version = output
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("env (GNU coreutils) "))
            .ok_or(ScanFailure("SECURITY_FIXTURE_UTILITY_INVALID"))?;
        require(
            !version.is_empty()
                && version.len() <= 64
                && version.bytes().all(|b| b.is_ascii_digit() || b == b'.'),
            "SECURITY_FIXTURE_UTILITY_INVALID",
        )?;
        eprintln!(
            "{} [INFO] SECURITY_FIXTURE_GNU_ENV version={version} sha256={}",
            protocol::unix_millis()?,
            private::executable_hash_bounded(&utility, self.deadline)?
        );
        for (option, mode) in [
            ("--block-signal=TERM", "blocked"),
            ("--ignore-signal=CHLD", "ignored"),
        ] {
            let mut command = Command::new(&utility);
            private::controlled(&mut command, &self.root);
            command.env(
                "NW_SECURITY_FIXTURE_DEADLINE",
                serde_json::to_string(&self.deadline.value()).private("SECURITY_FIXTURE_IO")?,
            );
            command
                .arg(option)
                .arg(env::current_exe().private("SECURITY_FIXTURE_IO")?)
                .args(["--fixture-child", mode])
                .arg(&self.root);
            let result = process::run(
                &mut command,
                Options::command(Duration::from_secs(2), self.deadline),
                || Ok(()),
            )?;
            result.successful()?;
            require(
                result.stdout.bytes == b"FIXTURE_STATE_OBSERVED_REJECTED\n",
                "SECURITY_SIGNAL_NEGATIVE_NOT_PROVEN",
            )?;
        }
        let mut debug = self.child("debug")?;
        debug.env("GITHUB_ACTIONS", "true").env("RUNNER_DEBUG", "1");
        process::run(
            &mut debug,
            Options::command(Duration::from_secs(2), self.deadline),
            || Ok(()),
        )?
        .successful()?;
        diagnostic("INFO", "SECURITY_ACTUAL_SIGNAL_STATE_DEBUG_PASS");
        Ok(())
    }
    pub(super) fn fault_cases(&self) -> Result<()> {
        let mut absent = Command::new(self.root.join("absent-program"));
        require(
            process::run(
                &mut absent,
                Options::command(Duration::from_secs(1), self.deadline),
                || Ok(()),
            )
            .is_err(),
            "SECURITY_SPAWN_FAILURE_ACCEPTED",
        )?;
        process::barrier()?;
        for mode in [
            "fault-subreaper",
            "fault-registration",
            "fault-discovery",
            "fault-probe",
            "fault-cleanup",
        ] {
            let root = self.root.join(mode);
            private::directory(&root)?;
            let mut command = Command::new(env::current_exe().private("SECURITY_FIXTURE_IO")?);
            private::controlled(&mut command, &root);
            command.env(
                "NW_SECURITY_FIXTURE_DEADLINE",
                serde_json::to_string(&self.deadline.value()).private("SECURITY_FIXTURE_IO")?,
            );
            command.args(["--fixture-child", mode]).arg(&root);
            let result = process::run(
                &mut command,
                Options::command(Duration::from_secs(8), self.deadline),
                || Ok(()),
            )?;
            require(
                result.status == Some(0)
                    && result.stdout.bytes == b"FIXTURE_INJECTED_FAILURE_RETAINED\n",
                "SECURITY_INJECTED_FAULT_ORACLE_FAILED",
            )?;
            let retained = private::read_bounded(&root.join("retained-path"), 4096, self.deadline)?;
            let retained =
                Path::new(std::str::from_utf8(&retained).private("SECURITY_FIXTURE_IO")?);
            require(
                retained.starts_with(&root) && retained.is_dir(),
                "SECURITY_PREMATURE_SCRATCH_REMOVAL",
            )?;
            result.barrier.recheck()?;
            fs::remove_dir_all(&root).private("SECURITY_FIXTURE_IO")?;
        }
        diagnostic("INFO", "SECURITY_MOCK_OWNERSHIP_FAULT_RETENTION_PASS");
        let root = self.root.join("report-growth");
        private::directory(&root)?;
        private::directory(&root.join("proof"))?;
        let context = protocol::Context {
            root: root.clone(),
            deadline: self.deadline,
            value: serde_json::json!({}),
        };
        let mut writer = Command::new(env::current_exe().private("SECURITY_FIXTURE_IO")?);
        private::controlled(&mut writer, &root);
        writer.env(
            "NW_SECURITY_FIXTURE_DEADLINE",
            serde_json::to_string(&self.deadline.value()).private("SECURITY_FIXTURE_IO")?,
        );
        writer.args(["--fixture-child", "report-growth"]).arg(&root);
        let outcome = process::run(
            &mut writer,
            Options::command(Duration::from_secs(3), self.deadline),
            || context.monitor(),
        )?;
        require(
            outcome.failure == Some(ScanFailure("SECURITY_REPORT_OVERSIZE"))
                && outcome.reaped == 1
                && fs::metadata(root.join("findings.json"))
                    .private("SECURITY_FIXTURE_IO")?
                    .len()
                    > private::REPORT_LIMIT,
            "SECURITY_ACTUAL_REPORT_LIMIT_NOT_PROVEN",
        )?;
        diagnostic("INFO", "SECURITY_ACTUAL_REPORT_GROWTH_REAP_PASS");
        Ok(())
    }
}
