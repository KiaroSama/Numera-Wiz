//! Shared CLI argument definitions for both `Numera Wiz` and `Numera-Wiz-cli`.
use crate::{access, agents_cli, artifacts_cli, config_cli, human};
use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(
    name = "Numera Wiz",
    version,
    about = "Numera Wiz — Pure Rust + FFmpeg Studio (Desktop, Web, CLI, MCP)"
)]
pub(crate) struct Args {
    #[arg(long, global = true)]
    pub(crate) data_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    pub(crate) components_dir: Option<PathBuf>,
    /// Select the effective profile for CLI/stdio, or the profile hosted by serve/HTTP bridge.
    #[arg(long, global = true)]
    pub(crate) access_profile: Option<String>,
    #[command(subcommand)]
    pub(crate) command: Option<Mode>,
}

#[derive(Subcommand)]
pub(crate) enum Mode {
    /// Create and inspect explicit policies, or issue/revoke file-delivered credentials.
    Access {
        #[arg(long, global = true)]
        json: bool,
        #[command(subcommand)]
        command: access::AccessCommand,
    },
    /// Prepare scoped client configuration for the current executable.
    Agents {
        #[command(subcommand)]
        command: agents_cli::Command,
    },
    #[command(name = "__owner", hide = true)]
    Owner,
    /// Save an authorized verified artifact to a new client-side file.
    Artifacts {
        #[command(subcommand)]
        command: artifacts_cli::Command,
    },
    /// Import settings from a legacy FFmWiz configuration.
    Config {
        #[command(subcommand)]
        command: config_cli::Command,
    },
    Projects {
        #[command(subcommand)]
        command: human::Projects,
    },
    Bins {
        #[command(subcommand)]
        command: human::Bins,
    },
    Sequences {
        #[command(subcommand)]
        command: human::Sequences,
    },
    Timeline {
        #[command(subcommand)]
        command: human::Timeline,
    },
    Clips {
        #[command(subcommand)]
        command: human::Clips,
    },
    Tracks {
        #[command(subcommand)]
        command: human::Tracks,
    },
    Markers {
        #[command(subcommand)]
        command: human::Markers,
    },
    History {
        #[command(subcommand)]
        command: human::History,
    },
    Shortcuts {
        #[command(subcommand)]
        command: human::Shortcuts,
    },
    Events {
        #[command(subcommand)]
        command: human::Events,
    },
    Media {
        #[command(subcommand)]
        command: human::Media,
    },
    /// Browse, inspect, plan, and apply all 481 canonical Annex B effects.
    Effects {
        #[command(subcommand)]
        command: human::Effects,
    },
    /// Invoke any canonical command ID across all 34 mandate domains.
    Op {
        command_id: String,
        #[arg(long)]
        params: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Inspect, configure, and benchmark multi-vendor GPU acceleration.
    Gpu {
        #[command(subcommand)]
        command: human::Gpu,
    },
    Previews {
        #[command(subcommand)]
        command: human::Previews,
    },
    /// Inspect and export chapters from a registered media file.
    Chapters {
        #[command(subcommand)]
        command: human::Chapters,
    },
    /// Export media metadata for exchange with other editors.
    Interchange {
        #[command(subcommand)]
        command: human::Interchange,
    },
    /// Review container and stream tag edits.
    Metadata {
        #[command(subcommand)]
        command: human::Metadata,
    },
    /// Review changes to selected encoded video signals.
    VideoSignaling {
        #[command(subcommand)]
        command: human::VideoSignaling,
    },
    /// Review audio or subtitle disposition changes.
    Disposition {
        #[command(subcommand)]
        command: human::Disposition,
    },
    Assets {
        #[command(subcommand)]
        command: human::Assets,
    },
    Streams {
        #[command(subcommand)]
        command: human::Streams,
    },
    Plans {
        #[command(subcommand)]
        command: human::Plans,
    },
    Jobs {
        #[command(subcommand)]
        command: human::Jobs,
    },
    Batches {
        #[command(subcommand)]
        command: human::Batches,
    },
    /// Review and execute explicit owner data-generation maintenance.
    Maintenance {
        #[command(subcommand)]
        command: human::Maintenance,
    },
    Logs {
        #[command(subcommand)]
        command: human::Logs,
    },
    /// Discover active development commands and their qualification limits.
    Commands {
        #[command(subcommand)]
        command: Option<human::Discovery>,
    },
    /// Submit a bounded canonical JSON request from a file or stdin.
    Request {
        #[arg(long)]
        file: Option<PathBuf>,
    },
    /// Official MCP adapter; default agent access remains discovery-only.
    Bridge {
        #[arg(long, default_value = "stdio", value_parser = ["stdio", "http"])]
        transport: String,
        #[arg(long, default_value_t = 1578)]
        port: u16,
        #[arg(long)]
        token_file: Option<PathBuf>,
        /// Use local native-owner authority explicitly; stdio only.
        #[arg(long, conflicts_with_all = ["access_profile", "token_file"])]
        native_owner: bool,
    },
    /// Start a loopback development application API and direct HTTP MCP.
    Serve {
        #[arg(long, default_value_t = 1578)]
        port: u16,
        #[arg(long)]
        token_file: Option<PathBuf>,
        #[arg(long)]
        open_browser: bool,
    },
    /// Interactive guided media wizard (Quick Outputs, Compositing, Split, Look, Cleanup).
    Wizard,
    /// Interactive lossless stream cleanup helper with smart naming and recursion guard.
    MuxClean {
        #[arg(long)]
        input: Option<PathBuf>,
        #[arg(long)]
        output: Option<PathBuf>,
    },
    /// Inspect detected FFmpeg/ffprobe paths, version, and source tier.
    FfmpegStatus,
    /// Report current scope without initializing a media GPU or display.
    Doctor,
}
