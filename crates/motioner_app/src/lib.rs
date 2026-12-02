//! Motioner command-line and application wiring.
//!
//! Two binary entry points share this library: `motioner.exe` (Windows GUI
//! subsystem, so double-clicking never opens a console) and `motioner-cli.exe`
//! (console subsystem, so `cmd`/PowerShell wait for it, `>` redirection works
//! and `%ERRORLEVEL%`/`$LASTEXITCODE` are set). Both call [`run_cli`].
//!
//! Wires the document, evaluator, renderer and export crates into a small
//! command-line front end:
//!
//! ```text
//! motioner render  <file.motion> --out <file.mp4> [--from N] [--to N] [--ffmpeg PATH]
//! motioner still   <file.motion> --frame N --out <file.png>
//! motioner info    <file.motion> [--json]
//! motioner bake    <file.motion> [--id ID]...
//! motioner query   <file.motion> [--frame N] [--node ID]
//! motioner edit    <file.motion> [--frame N] [--dry-run] <command>...
//! motioner ctl     [--endpoint FILE] <request>...
//! motioner preview <file.motion> [--control] ...
//! ```
//!
//! MDF diagnostics are printed with their source line and exit with code 2.
//! Every other failure (rendering, encoding, I/O, bad arguments, a failed
//! command) exits with code 1. `query`, `edit` and `ctl` print JSON
//! (`docs/agents.md`). `anyhow` is allowed here because this is the
//! application edge.

mod agent;
mod audio_out;
mod console;
mod corpus;
mod host;
mod toolcmd;
mod toolhost;
mod tools;
mod trace;
mod video_cache;

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use motioner_core::{Document, NodeContent};
use motioner_dsl::Limits;

use motioner_io::{
    decode_frame, decode_to_cache, mix_document, write_png, write_wav_i16, AssetKind, AudioStore,
    ExportError, FfmpegLocation, Mp4Encoder, Project, ProjectImages, ProjectOptions,
    ProjectSettings, VideoSettings, SAMPLE_RATE,
};
use motioner_render::{CpuTextMetrics, FontSet, ImageData, ImageSet};
use motioner_render::{FrameRenderer, RenderError};
use std::sync::Arc;

/// Printed by `--help` and on argument errors.
const HELP: &str = "\
Motioner - AI-first motion graphics

Usage:
  motioner new     <dir> [--name NAME] [--size WxH] [--fps N] [--duration FRAMES]
  motioner migrate <file.motion> <dir> [--name NAME]
  motioner render  <project|file.motion> --out <file.mp4> [--from N] [--to N] [--ffmpeg PATH] [--no-audio]
  motioner still   <project|file.motion> --frame N --out <file.png>
  motioner import  <project> <file>...
  motioner backup  <project>
  motioner info    <project|file.motion> [--json]
  motioner bake    <project|file.motion> [--id ID]...
  motioner query   <project|file.motion> [--frame N] [--node ID]
  motioner edit    <project|file.motion> [--frame N] [--dry-run] [--overrides|--code] <command>...
  motioner fmt     <project|file.motion> [--check]
  motioner lint    <project|file.motion>
  motioner ctl     [--endpoint FILE] <request>...
  motioner trace   export <project|dir> --out <file.jsonl> [--strategy S] [--since T]
  motioner trace   replay <file.jsonl>
  motioner corpus  check <dir> [--frames N]
  motioner tools   --schema
  motioner tool    <project|file.motion> <name> [--args JSON] [--out DIR]
  motioner tool    <project|file.motion> --batch FILE.jsonl
  motioner preview <project|file.motion> [--frame N] [--paused] [--exit-after-frames N]
                   [--exit-after-seconds F] [--window-size WxH] [--ui-scale F]
                   [--select ROW] [--screenshot <file.png>] [--control]
                   [--control-file FILE] [--continuous] [--memory-report]
                   [--persistent-ui]
  motioner --start [--window-size WxH] [--ui-scale F] [--screenshot <file.png>]
                   [--exit-after-frames N] [--exit-after-seconds F] [--hidden]
                   [--new-project]
  motioner --help
  motioner --version

A project is a `<name>.motioner/` folder (D-0045); every command also accepts
its folder, its `project.motion` or one of its composition files. A loose
`.motion` file keeps single-file mode with the process working directory as
its asset root.

Frames are integer indices. `render` draws the half-open range [from, to) and
defaults to the whole composition. `still` draws one frame. `preview` opens the
live editor window; `--exit-after-frames` closes it after N presented frames
(for smoke runs and CI), `--exit-after-seconds` closes it after that much wall
time (an idle window presents no frames), `--window-size` sets the window in
physical pixels, `--continuous` keeps the historical 60 fps loop for demos and
the heavy benchmark,
`--ui-scale` overrides the chrome scale (to check other DPI settings),
`--select` selects an outline row at startup and `--screenshot` writes the
window to a PNG after `--exit-after-frames` frames (1 by default) and closes
it. `--memory-report` prints one `memory-owners {json}` line when the window
closes (the same line is printed whenever `FERROUS_TRACE_FRAMES=1`).
`--persistent-ui` opts into the engine's offscreen partial-present path; it is
off by default and is measured before any default changes.

`new` creates the folder, manifest, a default composition and `editor.motion`.
`migrate` copies a loose program and the assets it references into a project.

`bake` folds <name>.overrides.motion into <name>.motion for nodes bound to a
top-level variable, appends one generated block and rewrites both files
atomically. Nodes created inside loops or functions cannot be baked and are
reported; their overrides stay in the overrides file.

Agents (docs/agents.md): `query` prints the scene at a frame as JSON. `edit`
runs commands through the editor's command layer, all or nothing, and prints
what changed. By default every edit is written into the program as MDF code
(write-through, D-0036) and the result includes the strategies and the code
diff; `--overrides` keeps the D-0022 behaviour of writing
<name>.overrides.motion, and `--dry-run` writes nothing. `fmt` rewrites a
program in the canonical style (`--check` only reports) and `lint` prints
advisory diagnostics. `preview --control` opens a local control endpoint;
`ctl` sends it commands and the queries state(), query(node=None) and
screenshot(path).";

/// Parsed command line.
#[derive(Debug, PartialEq)]
enum Command {
    /// Create a project folder.
    New(NewArgs),
    /// Copy a loose program into a project.
    Migrate(MigrateArgs),
    /// Render a frame range to an H.264 MP4.
    Render(RenderArgs),
    /// Render one frame to a PNG still.
    Still(StillArgs),
    /// Print composition information.
    Info(InfoArgs),
    /// Fold the overrides file into the program.
    Bake(BakeArgs),
    /// Open the live preview window.
    Preview(PreviewArgs),
    /// Print the scene as JSON.
    Query(agent::QueryArgs),
    /// Run commands on the program (write-through) or the overrides file.
    Edit(agent::EditArgs),
    /// Format a program in the canonical MDF style.
    Fmt(agent::FmtArgs),
    /// Print advisory lint diagnostics.
    Lint(agent::LintArgs),
    /// Drive a running editor.
    Ctl(agent::CtlArgs),
    /// Export or replay local edit traces.
    Trace(trace::TraceCommand),
    /// Validate a directory of generated programs.
    Corpus(corpus::CheckArgs),
    /// Print the agent tool schema.
    Tools,
    /// Run one D-0043 tool headless.
    Tool(toolcmd::ToolArgs),
    /// Print usage.
    Help,
    /// Print the version.
    Version,
    /// Open the start screen with no project.
    Desktop(DesktopArgs),
    /// Import media files into a project.
    Import(ImportArgs),
    /// Write a project backup now.
    Backup(BackupArgs),
}

/// Arguments of the `backup` command.
#[derive(Debug, PartialEq, Eq)]
struct BackupArgs {
    /// Project folder, manifest or composition.
    project: PathBuf,
}

/// Arguments of the `import` command.
#[derive(Debug, PartialEq, Eq)]
struct ImportArgs {
    /// Project folder, manifest or composition.
    project: PathBuf,
    /// Files to import.
    files: Vec<PathBuf>,
}

/// Arguments of the start screen (the no-argument launch).
#[derive(Debug, PartialEq, Default)]
struct DesktopArgs {
    /// Close the window after this many presented frames.
    exit_after_frames: Option<u64>,
    /// Close the window after this many seconds of wall time.
    exit_after_seconds: Option<f64>,
    /// Never map the window (idle benchmarks).
    hidden_window: bool,
    /// Window size in physical pixels.
    window_size: Option<(u32, u32)>,
    /// Chrome scale override, stored in thousandths.
    ui_scale_milli: Option<u32>,
    /// Capture the window to this PNG and close it.
    screenshot: Option<PathBuf>,
    /// Open the start screen on the New project dialog (screenshots).
    new_project: bool,
}

/// Arguments of the `new` command.
#[derive(Debug, PartialEq, Eq)]
struct NewArgs {
    /// Destination folder; `.motioner` is added when absent.
    dir: PathBuf,
    /// Project name; the folder stem when absent.
    name: Option<String>,
    /// Composition size.
    size: Option<(u32, u32)>,
    /// Frame rate.
    fps: Option<u32>,
    /// Composition length in frames.
    duration: Option<i64>,
}

/// Arguments of the `migrate` command.
#[derive(Debug, PartialEq, Eq)]
struct MigrateArgs {
    /// Loose program to copy.
    input: PathBuf,
    /// Destination folder.
    dir: PathBuf,
    /// Project name; the folder stem when absent.
    name: Option<String>,
}

/// Arguments of the `render` command.
#[derive(Debug, PartialEq, Eq)]
struct RenderArgs {
    /// MDF program.
    input: PathBuf,
    /// Destination MP4.
    output: PathBuf,
    /// First rendered frame (inclusive); `None` means the composition start.
    from: Option<i64>,
    /// Last rendered frame (exclusive); `None` means the composition end.
    to: Option<i64>,
    /// Explicit `ffmpeg` executable.
    ffmpeg: Option<PathBuf>,
    /// Do not mux the mixed audio track.
    no_audio: bool,
}

/// Arguments of the `still` command.
#[derive(Debug, PartialEq, Eq)]
struct StillArgs {
    /// MDF program.
    input: PathBuf,
    /// Frame to render.
    frame: i64,
    /// Destination PNG.
    output: PathBuf,
}

/// Arguments of the `info` command.
#[derive(Debug, PartialEq, Eq)]
struct InfoArgs {
    /// MDF program.
    input: PathBuf,
    /// Print JSON instead of text.
    json: bool,
}

/// Arguments of the `bake` command.
#[derive(Debug, PartialEq, Eq)]
struct BakeArgs {
    /// MDF program whose overrides file is folded in.
    input: PathBuf,
    /// Only bake these node identities (all of them when empty).
    ids: Vec<String>,
}

/// Arguments of the `preview` command.
#[allow(clippy::struct_excessive_bools)] // independent CLI switches
#[derive(Debug, PartialEq)]
struct PreviewArgs {
    /// MDF program.
    input: PathBuf,
    /// Initial frame.
    frame: Option<i64>,
    /// Start paused instead of playing.
    paused: bool,
    /// Close the window after this many presented frames.
    exit_after_frames: Option<u64>,
    /// Close the window after this many seconds of wall time.
    exit_after_seconds: Option<f64>,
    /// Never map the window (idle benchmarks).
    hidden_window: bool,
    /// Window size in physical pixels.
    window_size: Option<(u32, u32)>,
    /// Chrome scale override, stored in thousandths so the struct stays `Eq`.
    ui_scale_milli: Option<u32>,
    /// Outline row selected at startup.
    select: Option<usize>,
    /// Capture the window to this PNG and close it.
    screenshot: Option<PathBuf>,
    /// Endpoint file of the live control endpoint, when it is opened.
    control: Option<PathBuf>,
    /// Show the assets tab instead of the layers tab at startup.
    assets: bool,
    /// Draw continuously (benchmarks and demos) instead of on demand.
    continuous: bool,
    /// Print `memory-owners {json}` at exit (prompt 18 P7).
    memory_report: bool,
    /// Opt into the engine's persistent offscreen UI present path.
    persistent_ui: bool,
}

/// Why the run stopped and with which exit code.
pub(crate) enum Failure {
    /// An MDF lexical, parse or runtime diagnostic (exit code 2).
    Diagnostic(String),
    /// Any other application error (exit code 1).
    Error(anyhow::Error),
}

impl From<anyhow::Error> for Failure {
    fn from(error: anyhow::Error) -> Self {
        Self::Error(error)
    }
}

impl From<RenderError> for Failure {
    fn from(error: RenderError) -> Self {
        Self::Error(error.into())
    }
}

impl From<ExportError> for Failure {
    fn from(error: ExportError) -> Self {
        Self::Error(error.into())
    }
}

impl From<motioner_ui::UiError> for Failure {
    fn from(error: motioner_ui::UiError) -> Self {
        Self::Error(error.into())
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Diagnostic(report) => f.write_str(report),
            Self::Error(error) => write!(f, "{error:#}"),
        }
    }
}

/// Runs the command line and returns the process exit code.
///
/// The GUI binary (`motioner.exe`) and the console companion
/// (`motioner-cli.exe`) both call this, so a shell that waits for the console
/// binary gets exactly the same output and exit code.
#[must_use]
pub fn run_cli() -> ExitCode {
    // Prompt 17 S4/S6: the GUI binary never opens a console on double-click;
    // attaching the parent console first keeps the CLI output and exit codes
    // working from a terminal (pipes and redirection included). The console
    // companion is already attached and this is a no-op (the shell's handles
    // are kept).
    console::attach_parent_console();
    // Prompt 17 S0: start the engine's startup trace before anything else so
    // the origin is the application's first instruction, not `App::run`.
    motioner_ui::startup::begin_from_env();
    motioner_ui::startup::mark("motioner: main");
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(Failure::Diagnostic(report)) => {
            eprintln!("{report}");
            ExitCode::from(2)
        }
        Err(Failure::Error(error)) => {
            eprintln!("error: {error:#}");
            ExitCode::from(1)
        }
    }
}

/// Parses the arguments and dispatches the command. `Ok(false)` means a
/// command failed after printing its own (JSON) error.
fn run(args: &[OsString]) -> Result<bool, Failure> {
    let status = |status: agent::Status| matches!(status, agent::Status::Ok);
    match parse(args)? {
        Command::Help => {
            println!("{HELP}\n\n{}", agent::command_help());
            Ok(true)
        }
        Command::Version => {
            println!("motioner {}", env!("CARGO_PKG_VERSION"));
            Ok(true)
        }
        Command::Info(args) => run_info(&args).map(|()| true),
        Command::New(args) => run_new(&args).map(|()| true),
        Command::Migrate(args) => run_migrate(&args).map(|()| true),
        Command::Bake(args) => run_bake(&args).map(|()| true),
        Command::Still(args) => run_still(&args).map(|()| true),
        Command::Render(args) => run_render(&args).map(|()| true),
        Command::Preview(args) => run_preview(&args).map(|()| true),
        Command::Query(args) => Ok(status(agent::run_query(&args))),
        Command::Edit(args) => Ok(status(agent::run_edit(&args))),
        Command::Fmt(args) => Ok(status(agent::run_fmt(&args))),
        Command::Lint(args) => Ok(status(agent::run_lint(&args))),
        Command::Ctl(args) => Ok(status(agent::run_ctl(&args))),
        Command::Trace(args) => {
            args.run();
            Ok(true)
        }
        Command::Corpus(args) => match corpus::run(&args) {
            Ok(()) => Ok(true),
            Err(message) => Err(Failure::Error(anyhow!(message))),
        },
        Command::Tools => {
            println!("{}", tools::schema());
            Ok(true)
        }
        Command::Tool(args) => toolcmd::run(&args),
        Command::Desktop(args) => run_desktop(&args).map(|()| true),
        Command::Import(args) => run_import(&args).map(|()| true),
        Command::Backup(args) => run_backup(&args).map(|()| true),
    }
}

/// Parses the command line into a [`Command`].
fn parse(args: &[OsString]) -> Result<Command> {
    let Some(first) = args.first().and_then(|arg| arg.to_str()) else {
        return Ok(Command::Desktop(DesktopArgs::default()));
    };
    if first == "--help" || first == "-h" {
        return Ok(Command::Help);
    }
    if first == "--version" || first == "-V" {
        return Ok(Command::Version);
    }
    let rest = &args[1..];
    match first {
        "--start" => parse_desktop(rest),
        "import" => parse_import(rest),
        "backup" => parse_backup(rest),
        "new" => parse_new(rest),
        "migrate" => parse_migrate(rest),
        "render" => parse_render(rest),
        "still" => parse_still(rest),
        "info" => parse_info(rest),
        "bake" => parse_bake(rest),
        "preview" => parse_preview(rest),
        "query" => parse_query(rest),
        "edit" => parse_edit(rest),
        "fmt" => parse_fmt(rest),
        "lint" => parse_lint(rest),
        "ctl" => parse_ctl(rest),
        "trace" => parse_trace(rest),
        "corpus" => parse_corpus(rest),
        "tools" => parse_tools(rest),
        "tool" => parse_tool(rest),
        other
            if !other.starts_with('-')
                && (other.ends_with(".motion")
                    || other.ends_with(".motioner")
                    || Path::new(other).exists()) =>
        {
            // `motioner <path>` opens it directly.
            parse_preview(args)
        }
        other => bail!("unknown command '{other}' (try --help)"),
    }
}

/// Parses `backup <project>`.
fn parse_backup(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags("backup", args, true, &[], &[])?;
    if !parsed.rest.is_empty() {
        bail!("backup takes exactly one project");
    }
    Ok(Command::Backup(BackupArgs {
        project: parsed
            .input
            .ok_or_else(|| anyhow!("backup needs a project"))?,
    }))
}

/// Writes one backup snapshot and prints its folder.
fn run_backup(args: &BackupArgs) -> std::result::Result<(), Failure> {
    let project = Project::open(&args.project).map_err(|error| Failure::Error(anyhow!(error)))?;
    let info = project
        .snapshot(std::time::SystemTime::now())
        .map_err(|error| Failure::Error(anyhow!(error)))?;
    println!(
        "Backup {} ({} files, {} bytes)",
        info.path.display(),
        info.files,
        info.bytes
    );
    Ok(())
}

/// Parses `import <project> <file>...`.
fn parse_import(args: &[OsString]) -> Result<Command> {
    let mut values: Vec<PathBuf> = Vec::new();
    for argument in args {
        let Some(text) = argument.to_str() else {
            bail!("arguments must be valid UTF-8");
        };
        if text.starts_with("--") {
            bail!("unknown flag '{text}' for import");
        }
        values.push(PathBuf::from(text));
    }
    if values.len() < 2 {
        bail!("import takes a project and at least one file");
    }
    let project = values.remove(0);
    Ok(Command::Import(ImportArgs {
        project,
        files: values,
    }))
}

/// Imports files into a project and prints their keys.
fn run_import(args: &ImportArgs) -> std::result::Result<(), Failure> {
    let root = std::env::current_dir().unwrap_or_default();
    let host = host::Host::new(root);
    let services: &dyn motioner_ui::ProjectHost = &host;
    let composition = services
        .open_project(&args.project)
        .map_err(|message| Failure::Error(anyhow!(message)))?;
    for file in &args.files {
        let summary = services
            .import_asset(&composition, file)
            .map_err(|message| Failure::Error(anyhow!(message)))?;
        println!(
            "{} <- {} ({} bytes, used by {})",
            summary.key,
            file.display(),
            summary.size_bytes,
            summary.used_by
        );
    }
    Ok(())
}

/// Parses the start screen's smoke-test flags.
fn parse_desktop(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags(
        "start",
        args,
        false,
        &[
            "--window-size",
            "--ui-scale",
            "--screenshot",
            "--exit-after-frames",
            "--exit-after-seconds",
        ],
        &["--hidden", "--new-project"],
    )?;
    if !parsed.rest.is_empty() {
        bail!("the start screen takes no positional arguments");
    }
    Ok(Command::Desktop(DesktopArgs {
        exit_after_frames: parsed
            .value("--exit-after-frames")
            .map(parse_u64)
            .transpose()?,
        exit_after_seconds: parsed
            .value("--exit-after-seconds")
            .map(parse_seconds)
            .transpose()?,
        hidden_window: parsed.switches.contains(&"--hidden"),
        window_size: parsed.value("--window-size").map(parse_size).transpose()?,
        ui_scale_milli: parsed
            .value("--ui-scale")
            .map(|text| -> Result<u32> {
                let scale: f64 = text
                    .parse()
                    .with_context(|| format!("invalid scale '{text}' for --ui-scale"))?;
                if !(0.5..=4.0).contains(&scale) {
                    bail!("--ui-scale must be between 0.5 and 4.0, got '{text}'");
                }
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                Ok((scale * 1000.0).round() as u32)
            })
            .transpose()?,
        screenshot: parsed.value("--screenshot").map(PathBuf::from),
        new_project: parsed.switches.contains(&"--new-project"),
    }))
}

/// Parses a whole number.
fn parse_u64(text: &str) -> Result<u64> {
    text.parse()
        .with_context(|| format!("invalid whole number '{text}'"))
}

/// Parses a positive number of seconds.
fn parse_seconds(text: &str) -> Result<f64> {
    let seconds: f64 = text
        .parse()
        .with_context(|| format!("invalid seconds '{text}'"))?;
    if !seconds.is_finite() || seconds < 0.0 {
        bail!("seconds must be a non-negative finite number, got '{text}'");
    }
    Ok(seconds)
}

/// Parses `new <dir> [--name NAME] [--size WxH] [--fps N] [--duration FRAMES]`.
fn parse_new(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags(
        "new",
        args,
        false,
        &["--name", "--size", "--fps", "--duration"],
        &[],
    )?;
    if parsed.rest.len() > 1 {
        bail!("new takes one destination folder");
    }
    let dir = parsed
        .rest
        .first()
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("new needs a destination folder"))?;
    let size = parsed.value("--size").map(parse_size).transpose()?;
    let fps = parsed.value("--fps").map(parse_u32).transpose()?;
    let duration = parsed.value("--duration").map(parse_i64).transpose()?;
    Ok(Command::New(NewArgs {
        dir,
        name: parsed.value("--name").map(str::to_owned),
        size,
        fps,
        duration,
    }))
}

/// Parses `migrate <file.motion> <dir> [--name NAME]`.
fn parse_migrate(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags("migrate", args, false, &["--name"], &[])?;
    if parsed.rest.len() != 2 {
        bail!("migrate takes a .motion file and a destination folder");
    }
    Ok(Command::Migrate(MigrateArgs {
        input: PathBuf::from(&parsed.rest[0]),
        dir: PathBuf::from(&parsed.rest[1]),
        name: parsed.value("--name").map(str::to_owned),
    }))
}

/// Parses a `WxH` size value.
fn parse_size(text: &str) -> Result<(u32, u32)> {
    let (width, height) = text
        .split_once(['x', 'X'])
        .ok_or_else(|| anyhow!("--size expects WxH, got '{text}'"))?;
    Ok((parse_u32(width)?, parse_u32(height)?))
}

/// Parses a positive whole number.
fn parse_u32(text: &str) -> Result<u32> {
    let value: u32 = text
        .parse()
        .with_context(|| format!("invalid whole number '{text}'"))?;
    if value == 0 {
        bail!("'{text}' must be positive");
    }
    Ok(value)
}

/// Parses a positive frame count.
fn parse_i64(text: &str) -> Result<i64> {
    let value: i64 = text
        .parse()
        .with_context(|| format!("invalid whole number '{text}'"))?;
    if value <= 0 {
        bail!("'{text}' must be positive");
    }
    Ok(value)
}

/// Parses `render <file> --out <file> [--from N] [--to N] [--ffmpeg PATH]`.
fn parse_render(args: &[OsString]) -> Result<Command> {
    let mut input = None;
    let mut output = None;
    let mut from = None;
    let mut to = None;
    let mut ffmpeg = None;
    let mut no_audio = false;
    let mut index = 0;
    while index < args.len() {
        let Some(arg) = args[index].to_str() else {
            bail!("arguments must be valid UTF-8");
        };
        match arg {
            "--out" => {
                output = Some(PathBuf::from(flag_value(args, index, "--out")?));
                index += 2;
            }
            "--from" => {
                from = Some(frame_value(args, index, "--from")?);
                index += 2;
            }
            "--to" => {
                to = Some(frame_value(args, index, "--to")?);
                index += 2;
            }
            "--ffmpeg" => {
                ffmpeg = Some(PathBuf::from(flag_value(args, index, "--ffmpeg")?));
                index += 2;
            }
            "--no-audio" => {
                no_audio = true;
                index += 1;
            }
            other if other.starts_with("--") => bail!("unknown flag '{other}' for render"),
            _ => {
                if input.is_some() {
                    bail!("unexpected argument '{arg}' (already got the input file)");
                }
                input = Some(PathBuf::from(&args[index]));
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| anyhow!("render needs an input .motion file"))?;
    let output = output.ok_or_else(|| anyhow!("render needs --out <file.mp4>"))?;
    Ok(Command::Render(RenderArgs {
        input,
        output,
        from,
        to,
        ffmpeg,
        no_audio,
    }))
}

/// Parses `still <file> --frame N --out <file>`.
fn parse_still(args: &[OsString]) -> Result<Command> {
    let mut input = None;
    let mut frame = None;
    let mut output = None;
    let mut index = 0;
    while index < args.len() {
        let Some(arg) = args[index].to_str() else {
            bail!("arguments must be valid UTF-8");
        };
        match arg {
            "--frame" => {
                frame = Some(frame_value(args, index, "--frame")?);
                index += 2;
            }
            "--out" => {
                output = Some(PathBuf::from(flag_value(args, index, "--out")?));
                index += 2;
            }
            other if other.starts_with("--") => bail!("unknown flag '{other}' for still"),
            _ => {
                if input.is_some() {
                    bail!("unexpected argument '{arg}' (already got the input file)");
                }
                input = Some(PathBuf::from(&args[index]));
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| anyhow!("still needs an input .motion file"))?;
    let frame = frame.ok_or_else(|| anyhow!("still needs --frame N"))?;
    let output = output.ok_or_else(|| anyhow!("still needs --out <file.png>"))?;
    Ok(Command::Still(StillArgs {
        input,
        frame,
        output,
    }))
}

/// Parses `info <file> [--json]`.
fn parse_info(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags("info", args, true, &[], &["--json"])?;
    if !parsed.rest.is_empty() {
        bail!("info takes exactly one input file");
    }
    Ok(Command::Info(InfoArgs {
        input: parsed
            .input
            .clone()
            .ok_or_else(|| anyhow!("info needs an input .motion file"))?,
        json: parsed.switches.contains(&"--json"),
    }))
}

/// Flags and positional values of a command line.
struct Parsed {
    /// The first positional value, when the command takes an input file.
    input: Option<PathBuf>,
    /// Values of flags that take one.
    values: Vec<(&'static str, String)>,
    /// Switches that were given.
    switches: Vec<&'static str>,
    /// The other positional values, in order.
    rest: Vec<String>,
}

/// Splits `args` into the input file, flag values, switches and the
/// remaining positional values. Unknown `--` flags are errors.
fn parse_flags(
    command: &str,
    args: &[OsString],
    with_input: bool,
    value_flags: &[&'static str],
    switch_flags: &[&'static str],
) -> Result<Parsed> {
    let mut parsed = Parsed {
        input: None,
        values: Vec::new(),
        switches: Vec::new(),
        rest: Vec::new(),
    };
    let mut index = 0;
    while index < args.len() {
        let Some(arg) = args[index].to_str() else {
            bail!("arguments must be valid UTF-8");
        };
        if let Some(flag) = value_flags.iter().find(|flag| **flag == arg) {
            let value = flag_value(args, index, flag)?;
            let value = value
                .to_str()
                .ok_or_else(|| anyhow!("the value of {flag} must be valid UTF-8"))?;
            parsed.values.push((flag, value.to_owned()));
            index += 2;
            continue;
        }
        if let Some(flag) = switch_flags.iter().find(|flag| **flag == arg) {
            parsed.switches.push(flag);
            index += 1;
            continue;
        }
        if arg.starts_with("--") {
            bail!("unknown flag '{arg}' for {command}");
        }
        if with_input && parsed.input.is_none() {
            parsed.input = Some(PathBuf::from(&args[index]));
        } else {
            parsed.rest.push(arg.to_owned());
        }
        index += 1;
    }
    Ok(parsed)
}

impl Parsed {
    /// The last value given for `flag`.
    fn value(&self, flag: &str) -> Option<&str> {
        self.values
            .iter()
            .rev()
            .find(|(name, _)| *name == flag)
            .map(|(_, value)| value.as_str())
    }

    /// The `--frame` value.
    fn frame(&self) -> Result<Option<i64>> {
        self.value("--frame")
            .map(|text| {
                text.parse::<i64>()
                    .with_context(|| format!("invalid frame number '{text}' for --frame"))
            })
            .transpose()
    }
}

/// Parses `query <file> [--frame N] [--node ID] [--rig NAME]`, and the
/// positional alias `query rig <file> <instance>`.
fn parse_query(args: &[OsString]) -> Result<Command> {
    if args.first().and_then(|arg| arg.to_str()) == Some("rig") {
        if args.len() != 3 {
            bail!("query rig needs a file and an instance: query rig <file> <instance>");
        }
        let instance = args[2]
            .to_str()
            .ok_or_else(|| anyhow!("the rig instance name must be valid UTF-8"))?;
        return Ok(Command::Query(agent::QueryArgs {
            input: PathBuf::from(&args[1]),
            frame: None,
            node: None,
            rig: Some(instance.to_owned()),
        }));
    }
    let parsed = parse_flags("query", args, true, &["--frame", "--node", "--rig"], &[])?;
    if !parsed.rest.is_empty() {
        bail!("query takes one input file");
    }
    let node = parsed.value("--node").map(str::to_owned);
    let rig = parsed.value("--rig").map(str::to_owned);
    if node.is_some() && rig.is_some() {
        bail!("query takes --node or --rig, not both");
    }
    Ok(Command::Query(agent::QueryArgs {
        input: parsed
            .input
            .clone()
            .ok_or_else(|| anyhow!("query needs an input .motion file"))?,
        frame: parsed.frame()?,
        node,
        rig,
    }))
}

/// Parses `edit <file> [--frame N] [--dry-run] [--overrides] <command>...`.
fn parse_edit(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags(
        "edit",
        args,
        true,
        &["--frame"],
        &["--dry-run", "--overrides", "--code"],
    )?;
    let input = parsed
        .input
        .clone()
        .ok_or_else(|| anyhow!("edit needs an input .motion file"))?;
    if parsed.rest.is_empty() {
        bail!("edit needs at least one command, for example 'seek(30)'");
    }
    Ok(Command::Edit(agent::EditArgs {
        input,
        frame: parsed.frame()?,
        dry_run: parsed.switches.contains(&"--dry-run"),
        overrides: parsed.switches.contains(&"--overrides"),
        code: parsed.switches.contains(&"--code"),
        commands: parsed.rest,
    }))
}

/// Parses `fmt <file|project> [--check]`.
fn parse_fmt(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags("fmt", args, true, &[], &["--check"])?;
    if !parsed.rest.is_empty() {
        bail!("fmt takes one file or project");
    }
    Ok(Command::Fmt(agent::FmtArgs {
        input: parsed
            .input
            .clone()
            .ok_or_else(|| anyhow!("fmt needs a file or project"))?,
        check: parsed.switches.contains(&"--check"),
    }))
}

/// Parses `lint <file|project>`.
fn parse_lint(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags("lint", args, true, &[], &[])?;
    if !parsed.rest.is_empty() {
        bail!("lint takes one file or project");
    }
    Ok(Command::Lint(agent::LintArgs {
        input: parsed
            .input
            .clone()
            .ok_or_else(|| anyhow!("lint needs a file or project"))?,
    }))
}

/// Parses `ctl [--endpoint FILE] <request>...`.
fn parse_ctl(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags("ctl", args, false, &["--endpoint"], &[])?;
    if parsed.rest.is_empty() {
        bail!("ctl needs at least one request, for example 'state()'");
    }
    Ok(Command::Ctl(agent::CtlArgs {
        endpoint: parsed.value("--endpoint").map(PathBuf::from),
        requests: parsed.rest,
    }))
}

/// Parses `corpus check <dir> [--frames N]`.
fn parse_corpus(args: &[OsString]) -> Result<Command> {
    let Some(subcommand) = args.first().and_then(|value| value.to_str()) else {
        bail!("corpus needs a subcommand: check");
    };
    if subcommand != "check" {
        bail!("unknown corpus subcommand '{subcommand}' (check)");
    }
    let parsed = parse_flags("corpus check", &args[1..], true, &["--frames"], &[])?;
    if !parsed.rest.is_empty() {
        bail!("corpus check takes one directory");
    }
    let frames = parsed
        .value("--frames")
        .map(str::parse::<usize>)
        .transpose()
        .context("invalid --frames")?
        .unwrap_or(3);
    Ok(Command::Corpus(corpus::CheckArgs {
        input: parsed
            .input
            .ok_or_else(|| anyhow!("corpus check needs a directory"))?,
        frames,
    }))
}

/// Parses `tools --schema`.
fn parse_tools(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags("tools", args, false, &[], &["--schema"])?;
    if !parsed.rest.is_empty() || !parsed.switches.contains(&"--schema") {
        bail!("tools needs --schema");
    }
    Ok(Command::Tools)
}

/// Parses `tool <project|file> <name> [--args JSON] [--out DIR]` and
/// `tool <project|file> --batch FILE.jsonl`.
fn parse_tool(args: &[OsString]) -> Result<Command> {
    let parsed = parse_flags("tool", args, true, &["--args", "--out", "--batch"], &[])?;
    let batch = parsed.value("--batch").map(PathBuf::from);
    let name = parsed.rest.first().cloned();
    let args_json = parsed.value("--args").map(str::to_owned);
    let out = parsed.value("--out").map(PathBuf::from);
    if batch.is_some() && name.is_some() {
        bail!("tool takes either a tool name or --batch, not both");
    }
    if batch.is_none() && name.is_none() {
        bail!("tool needs a tool name (try `motioner tools --schema`)");
    }
    Ok(Command::Tool(toolcmd::ToolArgs {
        input: parsed
            .input
            .ok_or_else(|| anyhow!("tool needs a project or composition"))?,
        name,
        args: args_json,
        out,
        batch,
    }))
}

/// Parses `trace export|replay`.
fn parse_trace(args: &[OsString]) -> Result<Command> {
    let Some(subcommand) = args.first().and_then(|value| value.to_str()) else {
        bail!("trace needs a subcommand: export or replay");
    };
    let rest = &args[1..];
    match subcommand {
        "export" => {
            let parsed = parse_flags(
                "trace export",
                rest,
                true,
                &["--out", "--strategy", "--since"],
                &[],
            )?;
            if !parsed.rest.is_empty() {
                bail!("trace export takes one project or traces directory");
            }
            let out = parsed
                .value("--out")
                .map(PathBuf::from)
                .ok_or_else(|| anyhow!("trace export needs --out <file.jsonl>"))?;
            let strategy = parsed.value("--strategy").map(str::to_owned);
            let since = parsed.value("--since").map(str::to_owned);
            let input = parsed
                .input
                .clone()
                .ok_or_else(|| anyhow!("trace export needs a project or traces directory"))?;
            Ok(Command::Trace(trace::TraceCommand::Export(
                trace::ExportArgs {
                    input,
                    out,
                    strategy,
                    since,
                },
            )))
        }
        "replay" => {
            let parsed = parse_flags("trace replay", rest, true, &[], &[])?;
            if !parsed.rest.is_empty() {
                bail!("trace replay takes one JSONL file");
            }
            Ok(Command::Trace(trace::TraceCommand::Replay(
                trace::ReplayArgs {
                    input: parsed
                        .input
                        .ok_or_else(|| anyhow!("trace replay needs a JSONL file"))?,
                },
            )))
        }
        other => bail!("unknown trace subcommand '{other}' (export or replay)"),
    }
}

/// Parses `bake <file> [--id ID]...`.
fn parse_bake(args: &[OsString]) -> Result<Command> {
    let mut input = None;
    let mut ids = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let Some(arg) = args[index].to_str() else {
            bail!("arguments must be valid UTF-8");
        };
        match arg {
            "--id" => {
                let value = flag_value(args, index, "--id")?;
                let text = value
                    .to_str()
                    .ok_or_else(|| anyhow!("the value of --id must be valid UTF-8"))?;
                ids.push(text.to_owned());
                index += 2;
            }
            other if other.starts_with("--") => bail!("unknown flag '{other}' for bake"),
            _ => {
                if input.is_some() {
                    bail!("unexpected argument '{arg}' (already got the input file)");
                }
                input = Some(PathBuf::from(&args[index]));
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| anyhow!("bake needs an input .motion file"))?;
    Ok(Command::Bake(BakeArgs { input, ids }))
}

/// Parses `preview <file> [--frame N] [--paused] [--exit-after-frames N]`.
#[allow(clippy::too_many_lines)] // one arm per flag
fn parse_preview(args: &[OsString]) -> Result<Command> {
    let mut input = None;
    let mut frame = None;
    let mut paused = false;
    let mut exit_after_frames = None;
    let mut exit_after_seconds = None;
    let mut window_size = None;
    let mut ui_scale_milli = None;
    let mut select = None;
    let mut screenshot = None;
    let mut control = None;
    let mut assets = false;
    let mut continuous = false;
    let mut memory_report = false;
    let mut persistent_ui = false;
    let mut hidden = false;
    let mut index = 0;
    while index < args.len() {
        let Some(arg) = args[index].to_str() else {
            bail!("arguments must be valid UTF-8");
        };
        match arg {
            "--frame" => {
                frame = Some(frame_value(args, index, "--frame")?);
                index += 2;
            }
            "--paused" => {
                paused = true;
                index += 1;
            }
            "--exit-after-frames" => {
                exit_after_frames = Some(count_value(args, index, "--exit-after-frames")?);
                index += 2;
            }
            "--exit-after-seconds" => {
                let value = flag_value(args, index, "--exit-after-seconds")?;
                let text = value.to_str().ok_or_else(|| {
                    anyhow!("the value of --exit-after-seconds must be valid UTF-8")
                })?;
                exit_after_seconds = Some(parse_seconds(text)?);
                index += 2;
            }
            "--window-size" => {
                window_size = Some(size_value(args, index)?);
                index += 2;
            }
            "--ui-scale" => {
                ui_scale_milli = Some(scale_value(args, index)?);
                index += 2;
            }
            "--select" => {
                let row = count_value(args, index, "--select")?;
                select = Some(usize::try_from(row).context("--select row is too large")?);
                index += 2;
            }
            "--screenshot" => {
                screenshot = Some(PathBuf::from(flag_value(args, index, "--screenshot")?));
                index += 2;
            }
            "--assets" => {
                assets = true;
                index += 1;
            }
            "--continuous" => {
                continuous = true;
                index += 1;
            }
            "--memory-report" => {
                memory_report = true;
                index += 1;
            }
            "--persistent-ui" => {
                persistent_ui = true;
                index += 1;
            }
            "--hidden" => {
                hidden = true;
                index += 1;
            }
            "--control" => {
                control.get_or_insert_with(motioner_ui::default_endpoint_file);
                index += 1;
            }
            "--control-file" => {
                control = Some(PathBuf::from(flag_value(args, index, "--control-file")?));
                index += 2;
            }
            other if other.starts_with("--") => bail!("unknown flag '{other}' for preview"),
            _ => {
                if input.is_some() {
                    bail!("unexpected argument '{arg}' (already got the input file)");
                }
                input = Some(PathBuf::from(&args[index]));
                index += 1;
            }
        }
    }
    let input = input.ok_or_else(|| anyhow!("preview needs an input .motion file"))?;
    Ok(Command::Preview(PreviewArgs {
        input,
        frame,
        paused,
        exit_after_frames,
        exit_after_seconds,
        window_size,
        ui_scale_milli,
        select,
        screenshot,
        control,
        assets,
        continuous,
        memory_report,
        persistent_ui,
        hidden_window: hidden,
    }))
}

/// Parses the `WxH` value of `--window-size`.
fn size_value(args: &[OsString], index: usize) -> Result<(u32, u32)> {
    let value = flag_value(args, index, "--window-size")?;
    let text = value
        .to_str()
        .ok_or_else(|| anyhow!("the value of --window-size must be valid UTF-8"))?;
    let (w, h) = text
        .split_once(['x', 'X'])
        .ok_or_else(|| anyhow!("--window-size expects WxH, got '{text}'"))?;
    let w: u32 = w
        .parse()
        .with_context(|| format!("invalid width in '{text}'"))?;
    let h: u32 = h
        .parse()
        .with_context(|| format!("invalid height in '{text}'"))?;
    if !(320..=8192).contains(&w) || !(240..=8192).contains(&h) {
        bail!("--window-size must be between 320x240 and 8192x8192, got '{text}'");
    }
    Ok((w, h))
}

/// Parses the `--ui-scale` factor (0.5 to 4.0) into thousandths.
fn scale_value(args: &[OsString], index: usize) -> Result<u32> {
    let value = flag_value(args, index, "--ui-scale")?;
    let text = value
        .to_str()
        .ok_or_else(|| anyhow!("the value of --ui-scale must be valid UTF-8"))?;
    let scale: f64 = text
        .parse()
        .with_context(|| format!("invalid scale '{text}' for --ui-scale"))?;
    if !(0.5..=4.0).contains(&scale) {
        bail!("--ui-scale must be between 0.5 and 4.0, got '{text}'");
    }
    // In range, so the rounded value fits in u32.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok((scale * 1000.0).round() as u32)
}

/// Reads the value that follows a flag, rejecting a missing value or another
/// flag.
fn flag_value(args: &[OsString], index: usize, flag: &str) -> Result<OsString> {
    let Some(value) = args.get(index + 1) else {
        bail!("missing value for {flag}");
    };
    if value.to_str().is_some_and(|text| text.starts_with("--")) {
        bail!("missing value for {flag}");
    }
    Ok(value.clone())
}

/// Reads and parses the integer value that follows a frame flag.
fn frame_value(args: &[OsString], index: usize, flag: &str) -> Result<i64> {
    let value = flag_value(args, index, flag)?;
    let text = value
        .to_str()
        .ok_or_else(|| anyhow!("the value of {flag} must be valid UTF-8"))?;
    text.parse::<i64>()
        .with_context(|| format!("invalid frame number '{text}' for {flag}"))
}

/// Reads and parses the non-negative count that follows a flag.
fn count_value(args: &[OsString], index: usize, flag: &str) -> Result<u64> {
    let value = flag_value(args, index, flag)?;
    let text = value
        .to_str()
        .ok_or_else(|| anyhow!("the value of {flag} must be valid UTF-8"))?;
    text.parse::<u64>()
        .with_context(|| format!("invalid frame count '{text}' for {flag}"))
}
/// A resolved input: the composition file to load plus the asset root.
pub(crate) struct InputTarget {
    /// Program file to load and edit.
    composition: PathBuf,
    /// Project root, or the process working directory in single-file mode.
    root: PathBuf,
    /// The project, when the input belongs to one.
    project: Option<Project>,
}

/// Resolves a folder, a manifest or a program inside a project to the main
/// composition and its asset root (D-0045). A loose file keeps single-file
/// mode with the working directory as its root.
pub(crate) fn resolve_input(path: &Path) -> std::result::Result<InputTarget, Failure> {
    match Project::open(path) {
        Ok(project) => {
            let composition = project.composition_path(&project.settings().main);
            let root = project.root().to_path_buf();
            Ok(InputTarget {
                composition,
                root,
                project: Some(project),
            })
        }
        Err(motioner_io::ProjectError::NotFound { .. }) => Ok(InputTarget {
            composition: path.to_path_buf(),
            root: std::env::current_dir().unwrap_or_default(),
            project: None,
        }),
        Err(error) => Err(Failure::Error(anyhow!(error))),
    }
}

/// The `use()` resolver for a resolved input: the project root, or the
/// working directory in single-file mode (the same rule as `load_document`).
pub(crate) fn input_assets(target: &InputTarget) -> std::rc::Rc<dyn motioner_dsl::AssetResolver> {
    let root = target.project.as_ref().map_or_else(
        || target.root.clone(),
        |project| project.root().to_path_buf(),
    );
    std::rc::Rc::new(motioner_io::ProjectAssets::new(root))
}

/// Opens the start screen with no project (double-clicking the binary).
fn run_desktop(args: &DesktopArgs) -> std::result::Result<(), Failure> {
    let root = std::env::current_dir().unwrap_or_default();
    let services = {
        // Prompt 17 S0: pre-window work; the start-screen budget is 10 ms.
        let _span = motioner_ui::startup::span("motioner: host");
        host::Host::new(root)
    };
    let placement = services.state().window;
    let services: std::rc::Rc<dyn motioner_ui::ProjectHost> = std::rc::Rc::new(services);
    // Prompt 17 S2: the start screen needs only the engine's UI font. The
    // composition faces (and the measurer that parses them) are built when a
    // project opens, so this path no longer copies the bundled set.
    let options = motioner_ui::PreviewOptions {
        host: Some(std::rc::Rc::clone(&services)),
        start: None,
        exit_after_frames: args.exit_after_frames,
        exit_after_seconds: args.exit_after_seconds,
        hidden_window: args.hidden_window,
        window_size: args.window_size.or_else(|| {
            (placement.width > 0 && placement.height > 0)
                .then_some((placement.width, placement.height))
        }),
        #[allow(clippy::cast_precision_loss)]
        ui_scale: args.ui_scale_milli.map(|milli| milli as f32 / 1000.0),
        screenshot: args.screenshot.clone(),
        png_writer: Some(write_screenshot),
        text_metrics: None,
        fonts: None,
        start_mode: args.new_project.then_some(motioner_ui::StartMode::New),
        ..motioner_ui::PreviewOptions::default()
    };
    if let Some(path) = &args.screenshot {
        ensure_parent(path)?;
    }
    motioner_ui::run_app(options)?;
    if let Some(path) = &args.screenshot {
        println!("Wrote {}", path.display());
    }
    Ok(())
}

/// Opens the live preview window.
fn run_preview(args: &PreviewArgs) -> std::result::Result<(), Failure> {
    // The window reads both switches from the environment: its option struct
    // lives in `motioner_ui::window`, outside this lane, so the CLI sets the
    // documented variables before the app is built.
    if args.memory_report {
        std::env::set_var("MOTIONER_MEMORY_REPORT", "1");
    }
    if args.persistent_ui {
        std::env::set_var("MOTIONER_PERSISTENT_UI", "1");
    }
    let target = {
        let _span = motioner_ui::startup::span("motioner: resolve input");
        resolve_input(&args.input)?
    };
    let fonts = {
        let _span = motioner_ui::startup::span("motioner: project fonts");
        project_fonts(&target)
    };
    let resolver = std::rc::Rc::new(match &target.project {
        Some(project) => ProjectImages::new(project),
        None => ProjectImages::loose(&target.root),
    });
    let options = motioner_ui::PreviewOptions {
        frame: args.frame,
        paused: args.paused,
        exit_after_frames: args.exit_after_frames,
        exit_after_seconds: args.exit_after_seconds,
        window_size: args.window_size,
        #[allow(clippy::cast_precision_loss)] // at most 4000
        ui_scale: args.ui_scale_milli.map(|milli| milli as f32 / 1000.0),
        select: args.select,
        screenshot: args.screenshot.clone(),
        png_writer: Some(write_screenshot),
        control: args.control.clone(),
        text_metrics: Some(Arc::new(CpuTextMetrics::new(fonts.clone()))),
        fonts: Some(fonts),
        image_resolver: Some(resolver.clone()),
        video_resolver: Some(resolver),
        asset_resolver: Some(input_assets(&target)),
        host: Some(std::rc::Rc::new(host::Host::new(
            std::env::current_dir().unwrap_or_default(),
        ))),
        start: None,
        start_mode: None,
        panel_tab: args.assets.then_some(motioner_ui::LeftTab::Assets),
        continuous: args.continuous,
        hidden_window: args.hidden_window,
    };
    if let Some(path) = &args.screenshot {
        ensure_parent(path)?;
    }
    motioner_ui::run_preview(&target.composition, options)?;
    if let Some(path) = &args.screenshot {
        println!("Wrote {}", path.display());
    }
    Ok(())
}

/// The [`motioner_ui::PngWriter`] used for in-app screenshots.
fn write_screenshot(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<(), String> {
    write_png(path, width, height, rgba).map_err(|error| error.to_string())
}

/// The bundled faces plus every project face (D-0034, D-0045).
///
/// Project faces win on a family/weight clash. A project contributes its
/// registry fonts; single-file mode reads `assets/fonts/` under the root.
pub(crate) fn project_fonts(target: &InputTarget) -> FontSet {
    let mut fonts = FontSet::bundled();
    let label = match &target.project {
        Some(project) => project.root().join("assets"),
        None => target.root.join("assets/fonts"),
    };
    fonts.set_project_label(label.display().to_string());
    if let Some(project) = &target.project {
        if let Ok(faces) = motioner_io::project_fonts(project) {
            for face in faces {
                fonts.push_face(face.family, face.weight, face.bytes);
            }
        }
    }
    let dir = target.root.join("assets/fonts");
    if let Ok(project) = motioner_io::load_project_fonts(&dir) {
        for face in project {
            fonts.push_face(face.family, face.weight, face.bytes);
        }
    }
    fonts
}

/// Unique family names in `fonts`, sorted for the inspector picker.
fn font_families(fonts: &FontSet) -> Vec<String> {
    let mut families: Vec<String> = fonts.faces().map(|(family, _)| family.to_owned()).collect();
    families.sort();
    families.dedup();
    families
}

/// Loads and executes an MDF program inside `target`.
///
/// Returns the source text, the document and the image resolver. An MDF
/// diagnostic becomes [`Failure::Diagnostic`] so `main` can print it and exit
/// with code 2.
fn load_document(
    target: &InputTarget,
) -> std::result::Result<(String, Document, ProjectImages), Failure> {
    let path = &target.composition;
    let source = fs::read_to_string(path)
        .with_context(|| format!("cannot read {}", path.display()))
        .map_err(Failure::Error)?;
    let name = path.display().to_string();
    let metrics = CpuTextMetrics::new(project_fonts(target));
    let assets = motioner_io::ProjectAssets::new(target.root.clone());
    match motioner_dsl::run_with_assets(&source, &Limits::default(), &metrics, &assets) {
        Ok(mut document) => {
            let images = match &target.project {
                Some(project) => ProjectImages::new(project),
                None => ProjectImages::loose(&target.root),
            };
            for issue in document.resolve_images(&images) {
                eprintln!(
                    "warning: image {} ({}): {}",
                    issue.source, issue.node, issue.message
                );
            }
            for issue in document.resolve_videos(&images) {
                eprintln!(
                    "warning: video {} ({}): {}",
                    issue.source, issue.node, issue.message
                );
            }
            Ok((source, document, images))
        }
        Err(diagnostic) => Err(Failure::Diagnostic(diagnostic.render(&source, &name))),
    }
}

/// Every decoded image as the renderer's upload set.
pub(crate) fn image_set(images: &ProjectImages) -> ImageSet {
    let mut set = ImageSet::new();
    for image in images.decoded() {
        set.insert(ImageData {
            key: image.key,
            width: image.width,
            height: image.height,
            rgba8: image.rgba8,
            revision: 0,
        });
    }
    set
}

/// Creates the output's parent directory when it does not exist.
pub(crate) fn ensure_parent(path: &Path) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .with_context(|| format!("cannot create {}", parent.display()))?;
        }
    }
    Ok(())
}

/// Creates the project folder for `motioner new`.
fn run_new(args: &NewArgs) -> std::result::Result<(), Failure> {
    let dir = &args.dir;
    let default_name = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("untitled");
    let name = args.name.as_deref().unwrap_or(default_name);
    let mut settings = ProjectSettings::new(name);
    if let Some((width, height)) = args.size {
        settings.width = width;
        settings.height = height;
    }
    if let Some(fps) = args.fps {
        settings.fps_numerator = fps;
        settings.fps_denominator = 1;
    }
    if let Some(duration) = args.duration {
        settings.duration = duration;
    }
    let mut options = ProjectOptions::new(name);
    options.program = motioner_io::default_program(&settings, "Main");
    options.settings = settings;
    let project = Project::create(dir, &options).map_err(|error| Failure::Error(anyhow!(error)))?;
    println!("Created {}", project.root().display());
    println!(
        "Composition: {}",
        project.composition_path("main").display()
    );
    Ok(())
}

/// Copies a loose program and the assets it references into a project.
fn run_migrate(args: &MigrateArgs) -> std::result::Result<(), Failure> {
    let source = fs::read_to_string(&args.input)
        .with_context(|| format!("cannot read {}", args.input.display()))
        .map_err(Failure::Error)?;
    let default_name = args
        .dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("untitled");
    let name = args.name.as_deref().unwrap_or(default_name);
    let mut options = ProjectOptions::new(name);
    options.program = source;
    let mut project =
        Project::create(&args.dir, &options).map_err(|error| Failure::Error(anyhow!(error)))?;
    let root = std::env::current_dir().unwrap_or_default();
    let loose = InputTarget {
        composition: args.input.clone(),
        root: root.clone(),
        project: None,
    };
    let (_, document, _) = load_document(&loose)?;
    let mut imported = 0_usize;
    for node in document.nodes() {
        if let motioner_core::NodeContent::Image(image) = &node.content() {
            let candidate = root.join(&image.source);
            if candidate.is_file() {
                if let Ok(outcome) = project.import_file(&candidate) {
                    if !outcome.deduped {
                        imported += 1;
                    }
                }
            }
        }
    }
    let fonts_dir = root.join("assets/fonts");
    if let Ok(entries) = fs::read_dir(&fonts_dir) {
        for entry in entries.flatten() {
            if entry.path().is_file() {
                imported += usize::from(
                    project
                        .import_file(&entry.path())
                        .is_ok_and(|outcome| !outcome.deduped),
                );
            }
        }
    }
    println!(
        "Created {} from {} ({} asset(s) imported)",
        project.root().display(),
        args.input.display(),
        imported
    );
    Ok(())
}

/// Folds the overrides file into the program (`motioner bake`) through the
/// editor's `bake` command, so the CLI, the window and `ctl` share one
/// implementation.
fn run_bake(args: &BakeArgs) -> std::result::Result<(), Failure> {
    let target = resolve_input(&args.input)?;
    let fonts = project_fonts(&target);
    let families = font_families(&fonts);
    let mut editor = motioner_ui::Editor::open_with_assets(
        &target.composition,
        Arc::new(CpuTextMetrics::new(fonts)),
        input_assets(&target),
    )
    .map_err(|error| match error.kind {
        motioner_ui::ErrorKind::NoDocument => Failure::Diagnostic(error.message),
        _ => Failure::Error(anyhow!("{}", error.message)),
    })?;
    editor.set_font_families(families);
    for warning in editor.session().warnings() {
        println!("warning: line {}: {}", warning.line, warning.message);
    }
    let outcome = editor
        .execute(
            &motioner_ui::Command::Bake(args.ids.clone()),
            Duration::ZERO,
        )
        .map_err(|error| Failure::Error(anyhow!("{error}")))?;
    for line in outcome.summary.split("; ") {
        println!("{line}");
    }
    println!(
        "Wrote {} and {}",
        target.composition.display(),
        editor.session().overrides_path().display()
    );
    Ok(())
}

/// Prints composition facts for the `info` command.
fn run_info(args: &InfoArgs) -> std::result::Result<(), Failure> {
    let target = resolve_input(&args.input)?;
    let (_, document, _images) = load_document(&target)?;
    let composition = document.composition();
    let rate = composition.frame_rate();
    let frames = composition.duration();
    #[allow(clippy::cast_precision_loss)] // display only
    let seconds = frames as f64 * f64::from(rate.denominator()) / f64::from(rate.numerator());
    if args.json {
        let mut j = motioner_ui::Json::new();
        j.begin_object();
        j.key("file")
            .string(&target.composition.display().to_string());
        j.key("project").opt_string(
            target
                .project
                .as_ref()
                .map(|project| project.root().display().to_string())
                .as_deref(),
        );
        j.key("name").string(composition.name());
        j.key("width").int(i64::from(composition.width()));
        j.key("height").int(i64::from(composition.height()));
        j.key("fps")
            .string(&format!("{}/{}", rate.numerator(), rate.denominator()));
        j.key("duration").int(frames);
        j.key("seconds").number(seconds);
        j.key("nodes")
            .int(i64::try_from(document.len()).unwrap_or(i64::MAX));
        if let Some(project) = &target.project {
            j.key("assets")
                .int(i64::try_from(project.assets().len()).unwrap_or(i64::MAX));
            j.key("compositions")
                .int(i64::try_from(project.compositions().len()).unwrap_or(i64::MAX));
        }
        j.end_object();
        println!("{}", j.finish());
        return Ok(());
    }
    if let Some(project) = &target.project {
        println!("Project: {}", project.root().display());
        println!("Project name: {}", project.settings().name);
        println!("Main composition: {}", project.settings().main);
        println!("Compositions: {}", project.compositions().len());
        println!("Assets: {}", project.assets().len());
    }
    println!("File: {}", target.composition.display());
    println!("Composition: {}", composition.name());
    println!("Canvas: {}x{}", composition.width(), composition.height());
    println!(
        "Frame rate: {}/{} ({:.3} fps)",
        rate.numerator(),
        rate.denominator(),
        rate.as_f64()
    );
    println!("Duration: {frames} frames ({seconds:.3} s)");
    println!("Nodes: {}", document.len());
    Ok(())
}

/// Renders one frame to a PNG file.
fn run_still(args: &StillArgs) -> std::result::Result<(), Failure> {
    let target = resolve_input(&args.input)?;
    let (_, document, images) = load_document(&target)?;
    if let Some(issue) = document.first_unresolved_image() {
        return Err(Failure::Error(anyhow!(RenderError::UnresolvedImage {
            source: issue.source,
        })));
    }
    let composition = document.composition();
    if args.frame < 0 || args.frame >= composition.duration() {
        return Err(Failure::Error(anyhow!(
            "frame {} is outside the composition range 0..{}",
            args.frame,
            composition.duration()
        )));
    }
    ensure_parent(&args.output)?;

    let mut renderer = FrameRenderer::with_fonts(
        composition.width(),
        composition.height(),
        project_fonts(&target),
    )?;
    renderer.set_images(image_set(&images));
    for image in video_images(&images, &document, args.frame)? {
        renderer.set_image(image);
    }
    let mut rgba = Vec::new();
    renderer.render_frame(&document, args.frame, &mut rgba)?;
    write_png(
        &args.output,
        composition.width(),
        composition.height(),
        &rgba,
    )?;
    println!(
        "Wrote {} ({}x{}, frame {}, adapter {})",
        args.output.display(),
        composition.width(),
        composition.height(),
        args.frame,
        renderer.adapter_name()
    );
    Ok(())
}

/// Decodes the source frame of every video node visible at `frame`.
///
/// `still`/`render` always decode the original at full resolution; the
/// returned images reuse one texture key per node and bump the revision.
pub(crate) fn video_images(
    images: &ProjectImages,
    document: &Document,
    frame: motioner_core::Frame,
) -> Result<Vec<ImageData>> {
    if let Some(issue) = document.first_unresolved_video() {
        return Err(anyhow!(RenderError::UnresolvedImage {
            source: issue.source,
        }));
    }
    let rate = document.composition().frame_rate();
    let mut out = Vec::new();
    for node in document.nodes() {
        let NodeContent::Video(video) = node.content() else {
            continue;
        };
        let Some(asset) = video.asset else {
            continue;
        };
        let Some(source_frame) = video.source_frame(frame, rate) else {
            continue;
        };
        let Some(key) = video.texture_key(node.id()) else {
            continue;
        };
        let Some(path) = images.video_path(&video.source) else {
            return Err(anyhow!(RenderError::UnresolvedImage {
                source: video.source.clone(),
            }));
        };
        #[allow(clippy::cast_precision_loss)]
        let seconds = source_frame as f64 / asset.fps.as_f64();
        let rgba8 = decode_frame(
            &path,
            seconds,
            asset.width,
            asset.height,
            &FfmpegLocation::FromEnvOrPath,
        )?;
        out.push(ImageData {
            key,
            width: asset.width,
            height: asset.height,
            rgba8,
            revision: u64::try_from(frame).unwrap_or(0) + 1,
        });
    }
    Ok(out)
}

/// Decodes every audio asset a document references, keyed by registry key and
/// original name so the MDF source resolves either way.
fn audio_store(
    target: &InputTarget,
    document: &Document,
    location: &FfmpegLocation,
) -> Option<AudioStore> {
    let project = target.project.as_ref()?;
    let mut store = AudioStore::default();
    for node in document.nodes() {
        let source = match node.content() {
            NodeContent::Audio(audio) => audio.source.as_str(),
            NodeContent::Video(video) => video.source.as_str(),
            _ => continue,
        };
        let Some(entry) = project.find_asset(source) else {
            continue;
        };
        if !matches!(entry.kind, AssetKind::Audio | AssetKind::Video) {
            continue;
        }
        let Ok(pcm) = decode_to_cache(
            &project.assets_dir().join(entry.file_name()),
            &project.cache_dir(),
            &entry.hash,
            location,
        ) else {
            continue;
        };
        store.insert(entry.key.clone(), pcm.clone());
        store.insert(entry.original.clone(), pcm);
    }
    (!store.is_empty()).then_some(store)
}

/// Writes the mixed stereo track for `[from, to)` to `path`.
fn write_mix_wav(
    document: &Document,
    store: &AudioStore,
    from: i64,
    to: i64,
    path: &Path,
) -> std::result::Result<(), Failure> {
    let rate = document.composition().frame_rate();
    let numerator = u64::from(rate.numerator());
    let denominator = u64::from(rate.denominator());
    let samples_per_frame = u128::from(SAMPLE_RATE) * u128::from(denominator);
    let from_sample = u128::try_from(from).unwrap_or(0) * samples_per_frame / u128::from(numerator);
    let count = u128::try_from(to - from).unwrap_or(0) * samples_per_frame / u128::from(numerator);
    let count = usize::try_from(count)
        .map_err(|_| Failure::Error(anyhow!("the requested audio range is too long")))?;
    let from_sample = u64::try_from(from_sample).unwrap_or(0);
    let samples = mix_document(
        document,
        store,
        from_sample,
        count,
        &std::collections::HashSet::new(),
    );
    write_wav_i16(path, &samples, SAMPLE_RATE).map_err(|error| Failure::Error(error.into()))
}

/// Renders a frame range and streams it to ffmpeg.
fn run_render(args: &RenderArgs) -> std::result::Result<(), Failure> {
    let target = resolve_input(&args.input)?;
    let (_, document, images) = load_document(&target)?;
    if let Some(issue) = document.first_unresolved_image() {
        return Err(Failure::Error(anyhow!(RenderError::UnresolvedImage {
            source: issue.source,
        })));
    }
    let composition = document.composition();
    let duration = composition.duration();
    let from = args.from.unwrap_or(0);
    let to = args.to.unwrap_or(duration);
    if from < 0 || from >= to || to > duration {
        return Err(Failure::Error(anyhow!(
            "invalid frame range [{from}, {to}) for a {duration}-frame composition"
        )));
    }
    ensure_parent(&args.output)?;

    let rate = composition.frame_rate();
    let settings = VideoSettings {
        width: composition.width(),
        height: composition.height(),
        fps_numerator: rate.numerator(),
        fps_denominator: rate.denominator(),
        crf: VideoSettings::youtube_1080p().crf,
    };
    let location = args
        .ffmpeg
        .as_ref()
        .map_or(FfmpegLocation::FromEnvOrPath, |path| {
            FfmpegLocation::Path(path.clone())
        });

    let audio = if args.no_audio {
        None
    } else {
        audio_store(&target, &document, &location)
    };
    let wav = audio.as_ref().map(|store| {
        let path =
            std::env::temp_dir().join(format!("motioner-mix-{}-{}.wav", std::process::id(), from));
        write_mix_wav(&document, store, from, to, &path).map(|()| path)
    });
    let wav = match wav {
        Some(Ok(path)) => Some(path),
        Some(Err(error)) => return Err(error),
        None => None,
    };

    let mut renderer =
        FrameRenderer::with_fonts(settings.width, settings.height, project_fonts(&target))?;
    renderer.set_images(image_set(&images));
    let mut encoder =
        Mp4Encoder::start_with_audio(&args.output, &settings, &location, wav.as_deref())?;

    let started = Instant::now();
    let streamed = stream_frames(&mut renderer, &mut encoder, &document, &images, from, to)?;
    let encode = encoder.finish()?;
    if let Some(path) = wav {
        let _ = std::fs::remove_file(path);
    }
    let elapsed = started.elapsed();
    let seconds = elapsed.as_secs_f64();
    println!(
        "Rendered {} frames in {seconds:.3} s ({} encoded)",
        streamed.completed, encode.frames
    );
    print_average("render", streamed.render_time, streamed.completed);
    print_average("encode", streamed.encode_time, streamed.completed);
    println!("Adapter: {}", renderer.adapter_name());
    println!("Missing glyphs: {}", streamed.missing_glyphs);
    println!("Output: {}", args.output.display());
    Ok(())
}

/// Counters of [`stream_frames`].
struct Streamed {
    /// Frames encoded into the MP4.
    completed: u64,
    /// Time spent rendering frames (readback wait excluded).
    render_time: Duration,
    /// Time spent pushing frames into the encoder.
    encode_time: Duration,
    /// Glyphs the frames needed and the atlas did not have.
    missing_glyphs: u64,
}

/// Renders `[from, to)` and streams the frames, in order, to `encoder`.
///
/// Motion blur composites sub-frame readbacks, so it keeps the synchronous
/// path. Everything else pipelines the engine readback ring: render the frame,
/// submit the target, and encode the oldest mapped frame while the next one
/// renders, so the GPU never waits on the CPU (prompt 18 P6).
fn stream_frames(
    renderer: &mut FrameRenderer,
    encoder: &mut Mp4Encoder,
    document: &Document,
    images: &ProjectImages,
    from: motioner_core::Frame,
    to: motioner_core::Frame,
) -> std::result::Result<Streamed, Failure> {
    let total = u64::try_from(to - from).unwrap_or(0);
    let started = Instant::now();
    let mut streamed = Streamed {
        completed: 0,
        render_time: Duration::ZERO,
        encode_time: Duration::ZERO,
        missing_glyphs: 0,
    };
    let mut rgba = Vec::new();
    let pipelined = !document.composition().motion_blur();
    let ring = 3_usize;
    let mut pending = 0_usize;
    for frame in from..to {
        let render_start = Instant::now();
        for image in video_images(images, document, frame)? {
            renderer.set_image(image);
        }
        let stats = if pipelined {
            let stats = renderer.render_frame_deferred(document, frame)?;
            renderer.submit_readback()?;
            pending += 1;
            stats
        } else {
            renderer.render_frame(document, frame, &mut rgba)?
        };
        streamed.render_time += render_start.elapsed();
        streamed.missing_glyphs = streamed
            .missing_glyphs
            .saturating_add(u64::from(stats.missing_glyphs));
        if pipelined {
            while pending >= ring {
                if renderer.take_readback(&mut rgba)? {
                    pending -= 1;
                    push_frame(encoder, &rgba, &mut streamed)?;
                }
            }
        } else {
            push_frame(encoder, &rgba, &mut streamed)?;
        }
        if streamed.completed.is_multiple_of(30) {
            let percent = if total == 0 {
                100.0
            } else {
                #[allow(clippy::cast_precision_loss)] // progress display only
                let value = streamed.completed as f64 / total as f64 * 100.0;
                value
            };
            println!(
                "frame {}/{} ({percent:.1}%) elapsed {:.2} s",
                streamed.completed,
                total,
                started.elapsed().as_secs_f64()
            );
        }
    }
    while pending > 0 {
        if renderer.take_readback(&mut rgba)? {
            pending -= 1;
            push_frame(encoder, &rgba, &mut streamed)?;
        }
    }
    Ok(streamed)
}

/// Pushes one frame into the encoder and accounts for it.
fn push_frame(
    encoder: &mut Mp4Encoder,
    rgba: &[u8],
    streamed: &mut Streamed,
) -> std::result::Result<(), Failure> {
    let encode_start = Instant::now();
    encoder.push_frame(rgba)?;
    streamed.encode_time += encode_start.elapsed();
    streamed.completed += 1;
    Ok(())
}

/// Prints one per-frame average timing line.
fn print_average(stage: &str, total: Duration, frames: u64) {
    #[allow(clippy::cast_precision_loss)] // timing report only
    let frames = frames as f64;
    let average = if frames == 0.0 {
        0.0
    } else {
        total.as_secs_f64() * 1000.0 / frames
    };
    println!("  {stage}: {average:.3} ms/frame");
}

#[cfg(test)]
mod tests {
    use super::{agent, parse, BakeArgs, Command, PreviewArgs, RenderArgs, StillArgs};
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn parses_new_and_migrate() {
        assert_eq!(
            parse(&args(&[
                "new",
                "demo",
                "--name",
                "Demo",
                "--size",
                "1280x720",
                "--fps",
                "30",
                "--duration",
                "120"
            ]))
            .unwrap(),
            Command::New(super::NewArgs {
                dir: PathBuf::from("demo"),
                name: Some("Demo".to_owned()),
                size: Some((1280, 720)),
                fps: Some(30),
                duration: Some(120),
            })
        );
        assert_eq!(
            parse(&args(&["migrate", "show.motion", "demo", "--name", "Demo"])).unwrap(),
            Command::Migrate(super::MigrateArgs {
                input: PathBuf::from("show.motion"),
                dir: PathBuf::from("demo"),
                name: Some("Demo".to_owned()),
            })
        );
        assert!(parse(&args(&["new"])).is_err());
        assert!(parse(&args(&["new", "a", "b"])).is_err());
        assert!(parse(&args(&["new", "a", "--size", "wide"])).is_err());
        assert!(parse(&args(&["new", "a", "--fps", "0"])).is_err());
        assert!(parse(&args(&["migrate", "a.motion"])).is_err());
        assert!(parse(&args(&["migrate", "a.motion", "b", "c"])).is_err());
    }

    #[test]
    fn parses_render_with_all_options() {
        let command = parse(&args(&[
            "render",
            "in.motion",
            "--out",
            "out.mp4",
            "--from",
            "10",
            "--to",
            "20",
            "--ffmpeg",
            "ffmpeg.exe",
        ]))
        .unwrap();
        assert_eq!(
            command,
            Command::Render(RenderArgs {
                input: PathBuf::from("in.motion"),
                output: PathBuf::from("out.mp4"),
                from: Some(10),
                to: Some(20),
                ffmpeg: Some(PathBuf::from("ffmpeg.exe")),
                no_audio: false,
            })
        );
    }

    #[test]
    fn parses_render_defaults_to_the_whole_composition() {
        let command = parse(&args(&["render", "in.motion", "--out", "out.mp4"])).unwrap();
        assert_eq!(
            command,
            Command::Render(RenderArgs {
                input: PathBuf::from("in.motion"),
                output: PathBuf::from("out.mp4"),
                from: None,
                to: None,
                ffmpeg: None,
                no_audio: false,
            })
        );
    }

    #[test]
    fn parses_still_and_info() {
        assert_eq!(
            parse(&args(&[
                "still",
                "in.motion",
                "--frame",
                "7",
                "--out",
                "f.png"
            ]))
            .unwrap(),
            Command::Still(StillArgs {
                input: PathBuf::from("in.motion"),
                frame: 7,
                output: PathBuf::from("f.png"),
            })
        );
        assert!(matches!(
            parse(&args(&["info", "in.motion"])).unwrap(),
            Command::Info(_)
        ));
    }

    #[test]
    fn parses_preview_with_all_options() {
        assert_eq!(
            parse(&args(&[
                "preview",
                "in.motion",
                "--frame",
                "42",
                "--paused",
                "--exit-after-frames",
                "600",
                "--window-size",
                "1280x720",
                "--ui-scale",
                "1.25",
                "--select",
                "3",
                "--screenshot",
                "shot.png",
                "--control-file",
                "ctl.txt",
            ]))
            .unwrap(),
            Command::Preview(PreviewArgs {
                input: PathBuf::from("in.motion"),
                frame: Some(42),
                paused: true,
                exit_after_frames: Some(600),
                exit_after_seconds: None,
                window_size: Some((1280, 720)),
                ui_scale_milli: Some(1250),
                select: Some(3),
                screenshot: Some(PathBuf::from("shot.png")),
                control: Some(PathBuf::from("ctl.txt")),
                assets: false,
                continuous: false,
                memory_report: false,
                persistent_ui: false,
                hidden_window: false,
            })
        );
        assert_eq!(
            parse(&args(&[
                "preview",
                "in.motion",
                "--memory-report",
                "--persistent-ui"
            ]))
            .unwrap(),
            Command::Preview(PreviewArgs {
                input: PathBuf::from("in.motion"),
                frame: None,
                paused: false,
                exit_after_frames: None,
                exit_after_seconds: None,
                window_size: None,
                ui_scale_milli: None,
                select: None,
                screenshot: None,
                control: None,
                assets: false,
                continuous: false,
                memory_report: true,
                persistent_ui: true,
                hidden_window: false,
            })
        );
    }

    #[test]
    fn parses_preview_defaults() {
        assert_eq!(
            parse(&args(&["preview", "in.motion"])).unwrap(),
            Command::Preview(PreviewArgs {
                input: PathBuf::from("in.motion"),
                frame: None,
                paused: false,
                exit_after_frames: None,
                exit_after_seconds: None,
                window_size: None,
                ui_scale_milli: None,
                select: None,
                screenshot: None,
                control: None,
                assets: false,
                continuous: false,
                memory_report: false,
                persistent_ui: false,
                hidden_window: false,
            })
        );
    }

    #[test]
    fn rejects_bad_preview_arguments() {
        assert!(parse(&args(&["preview"])).is_err());
        assert!(parse(&args(&["preview", "in.motion", "--frame"])).is_err());
        assert!(parse(&args(&[
            "preview",
            "in.motion",
            "--exit-after-frames",
            "-1"
        ]))
        .is_err());
        assert!(parse(&args(&["preview", "in.motion", "--bogus"])).is_err());
        assert!(parse(&args(&["preview", "a.motion", "b.motion"])).is_err());
        assert!(parse(&args(&["preview", "a.motion", "--window-size", "1280"])).is_err());
        assert!(parse(&args(&["preview", "a.motion", "--window-size", "10x10"])).is_err());
        assert!(parse(&args(&["preview", "a.motion", "--ui-scale", "9"])).is_err());
        assert!(parse(&args(&["preview", "a.motion", "--ui-scale", "big"])).is_err());
    }

    #[test]
    fn parses_bake_with_ids() {
        assert_eq!(
            parse(&args(&[
                "bake",
                "in.motion",
                "--id",
                "title",
                "--id",
                "card"
            ]))
            .unwrap(),
            Command::Bake(BakeArgs {
                input: PathBuf::from("in.motion"),
                ids: vec!["title".to_owned(), "card".to_owned()],
            })
        );
        assert_eq!(
            parse(&args(&["bake", "in.motion"])).unwrap(),
            Command::Bake(BakeArgs {
                input: PathBuf::from("in.motion"),
                ids: Vec::new(),
            })
        );
        assert!(parse(&args(&["bake"])).is_err());
        assert!(parse(&args(&["bake", "a.motion", "--id"])).is_err());
        assert!(parse(&args(&["bake", "a.motion", "b.motion"])).is_err());
        assert!(parse(&args(&["bake", "a.motion", "--bogus"])).is_err());
    }

    #[test]
    fn parses_the_agent_commands() {
        assert_eq!(
            parse(&args(&[
                "query", "a.motion", "--frame", "30", "--node", "title"
            ]))
            .unwrap(),
            Command::Query(agent::QueryArgs {
                input: PathBuf::from("a.motion"),
                frame: Some(30),
                node: Some("title".to_owned()),
                rig: None,
            })
        );
        assert_eq!(
            parse(&args(&["query", "a.motion", "--rig", "mascot"])).unwrap(),
            Command::Query(agent::QueryArgs {
                input: PathBuf::from("a.motion"),
                frame: None,
                node: None,
                rig: Some("mascot".to_owned()),
            })
        );
        assert_eq!(
            parse(&args(&["query", "rig", "a.motion", "mascot"])).unwrap(),
            Command::Query(agent::QueryArgs {
                input: PathBuf::from("a.motion"),
                frame: None,
                node: None,
                rig: Some("mascot".to_owned()),
            })
        );
        assert_eq!(
            parse(&args(&[
                "edit",
                "a.motion",
                "--dry-run",
                "seek(3)",
                "--frame",
                "9",
                "visible(\"x\", false)"
            ]))
            .unwrap(),
            Command::Edit(agent::EditArgs {
                input: PathBuf::from("a.motion"),
                frame: Some(9),
                dry_run: true,
                overrides: false,
                code: false,
                commands: vec!["seek(3)".to_owned(), "visible(\"x\", false)".to_owned()],
            })
        );
        assert_eq!(
            parse(&args(&[
                "edit",
                "a.motion",
                "--overrides",
                "edit(\"x\", \"opacity\", 0.5)"
            ]))
            .unwrap(),
            Command::Edit(agent::EditArgs {
                input: PathBuf::from("a.motion"),
                frame: None,
                dry_run: false,
                overrides: true,
                code: false,
                commands: vec!["edit(\"x\", \"opacity\", 0.5)".to_owned()],
            })
        );
        assert_eq!(
            parse(&args(&["fmt", "a.motion", "--check"])).unwrap(),
            Command::Fmt(agent::FmtArgs {
                input: PathBuf::from("a.motion"),
                check: true,
            })
        );
        assert_eq!(
            parse(&args(&["lint", "demo.motioner"])).unwrap(),
            Command::Lint(agent::LintArgs {
                input: PathBuf::from("demo.motioner"),
            })
        );
        assert!(parse(&args(&["fmt"])).is_err());
        assert!(parse(&args(&["lint"])).is_err());
        assert!(parse(&args(&["fmt", "a.motion", "b.motion"])).is_err());
        assert_eq!(
            parse(&args(&["ctl", "--endpoint", "e.txt", "state()", "seek(1)"])).unwrap(),
            Command::Ctl(agent::CtlArgs {
                endpoint: Some(PathBuf::from("e.txt")),
                requests: vec!["state()".to_owned(), "seek(1)".to_owned()],
            })
        );
        assert!(parse(&args(&["edit", "a.motion"])).is_err());
        assert!(parse(&args(&["ctl"])).is_err());
        assert!(parse(&args(&["query"])).is_err());
        assert!(parse(&args(&["query", "a.motion", "--bogus"])).is_err());
        assert!(matches!(
            parse(&args(&["info", "a.motion", "--json"])).unwrap(),
            Command::Info(super::InfoArgs { json: true, .. })
        ));
    }

    #[test]
    fn the_help_lists_every_command() {
        let help = agent::command_help();
        for kind in motioner_ui::CommandKind::ALL {
            assert!(help.contains(kind.signature()), "{}", kind.name());
        }
    }

    #[test]
    fn no_arguments_opens_the_start_screen_and_help_is_explicit() {
        assert_eq!(
            parse(&args(&[])).unwrap(),
            Command::Desktop(super::DesktopArgs::default())
        );
        assert_eq!(parse(&args(&["--help"])).unwrap(), Command::Help);
        assert_eq!(parse(&args(&["--version"])).unwrap(), Command::Version);
    }

    #[test]
    fn a_path_opens_directly() {
        assert!(matches!(
            parse(&args(&["in.motion"])).unwrap(),
            Command::Preview(_)
        ));
        assert!(matches!(
            parse(&args(&["demo.motioner", "--paused"])).unwrap(),
            Command::Preview(_)
        ));
        assert!(parse(&args(&["nope"])).is_err());
    }

    #[test]
    fn rejects_missing_values() {
        assert!(parse(&args(&["render", "in.motion", "--out"])).is_err());
        assert!(parse(&args(&["render", "in.motion", "--out", "--from"])).is_err());
        assert!(parse(&args(&["still", "in.motion", "--out", "f.png"])).is_err());
        assert!(parse(&args(&["still", "in.motion", "--frame"])).is_err());
        assert!(parse(&args(&["render", "in.motion"])).is_err());
    }

    #[test]
    fn rejects_unknown_flags_and_commands() {
        assert!(parse(&args(&["render", "in.motion", "--out", "o.mp4", "--bogus"])).is_err());
        assert!(parse(&args(&[
            "still",
            "in.motion",
            "--frame",
            "0",
            "--out",
            "f.png",
            "-x"
        ]))
        .is_err());
        assert!(parse(&args(&["nope"])).is_err());
        assert!(parse(&args(&["info"])).is_err());
        assert!(parse(&args(&["info", "a.motion", "b.motion"])).is_err());
    }

    #[test]
    fn rejects_bad_frame_numbers() {
        assert!(parse(&args(&[
            "still",
            "in.motion",
            "--frame",
            "banana",
            "--out",
            "f.png"
        ]))
        .is_err());
        assert!(parse(&args(&[
            "render",
            "in.motion",
            "--out",
            "o.mp4",
            "--from",
            "x"
        ]))
        .is_err());
    }
}
