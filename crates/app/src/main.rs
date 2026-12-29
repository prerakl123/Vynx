//! The editor window.
//!
//! ```text
//! cargo run --release -p editor-app -- [--recovery-dir <folder>] [--no-motion] [file ...]
//! ```
//!
//! `--script` runs a timed test in a real window and exits: 5 s still, 5 s of blinking,
//! 200 key presses and 300 scroll steps, then the same keys and steps with a split. It
//! never saves, never touches the clipboard, and keeps its recovery data in a
//! temporary folder. For each part it prints CPU use, CPU time per step, the time our
//! own code took per step, and memory. CPU and memory need Linux.

// No console window beside the editor on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod keymap;
mod paint;
mod script;
mod strings;
#[cfg(test)]
mod tests;
mod theme;
#[allow(clippy::all)]
mod ui;

use app::App;
use editor_text::Recovery;
use slint::ComponentHandle;
use std::{
    env,
    error::Error,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Instant,
};
use strings::{Key, fill};

/// The product name. It must not be written anywhere else in the code.
pub const NAME: &str = "Vynx";

struct Options {
    files: Vec<PathBuf>,
    recovery: Option<PathBuf>,
    motion: bool,
    script: bool,
}

fn options(args: impl Iterator<Item = std::ffi::OsString>) -> Option<Options> {
    let mut options = Options { files: Vec::new(), recovery: None, motion: true, script: false };
    let mut args = args.skip(1);
    let mut only_files = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--") if !only_files => only_files = true,
            Some("--recovery-dir") if !only_files => options.recovery = Some(args.next()?.into()),
            Some("--no-motion") if !only_files => options.motion = false,
            Some("--script") if !only_files => options.script = true,
            Some(other) if !only_files && other.starts_with('-') => return None,
            _ => options.files.push(arg.into()),
        }
    }
    Some(options)
}

/// Where unsaved work is kept, following the habits of each system.
fn recovery_dir() -> Option<PathBuf> {
    let folder = |name: &str| env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = if cfg!(windows) {
        folder("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        folder("HOME")?.join("Library/Application Support")
    } else {
        folder("XDG_STATE_HOME").or_else(|| Some(folder("HOME")?.join(".local/state")))?
    };
    Some(base.join(NAME.to_lowercase()).join("recovery"))
}

/// A folder of our own, for tests and for when the usual one cannot be used.
fn temporary_dir() -> PathBuf {
    env::temp_dir().join(format!("{}-{}", NAME.to_lowercase(), std::process::id()))
}

/// Opens the recovery folder, or a temporary one with a warning for the status line.
fn open_recovery(wanted: Option<&Path>) -> Result<(Recovery, Option<String>), Box<dyn Error>> {
    if let Some(Ok(recovery)) = wanted.map(Recovery::open) {
        return Ok((recovery, None));
    }
    let dir = temporary_dir();
    let warning = fill(Key::RecoveryElsewhere, &[&dir.to_string_lossy()]);
    Ok((Recovery::open(dir)?, Some(warning)))
}

fn run(options: Options, began: Instant) -> Result<(), Box<dyn Error>> {
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()?;
    let wanted = if options.script { Some(temporary_dir()) } else { options.recovery.or_else(recovery_dir) };
    let (recovery, warning) = open_recovery(wanted.as_deref())?;
    let ui = ui::Shell::new()?;
    if options.script {
        ui.window().set_size(slint::LogicalSize::new(1366.0, 768.0));
    } else {
        ui.window().set_size(slint::LogicalSize::new(1100.0, 720.0));
    }
    let app = App::start(
        &ui,
        &theme::DARK,
        recovery,
        &options.files,
        options.motion,
        Box::new(move || began.elapsed()),
    );
    if let Some(warning) = warning {
        app.borrow_mut().warn(warning);
    }
    let script = options.script.then(|| script::start(&app, began));
    ui.run()?;
    drop(script);
    app.borrow_mut().finish();
    // The recovery thread finishes writing when the last user of it is gone.
    drop(app);
    if options.script {
        let _ = std::fs::remove_dir_all(temporary_dir());
    }
    Ok(())
}

fn main() -> ExitCode {
    let began = Instant::now();
    let Some(options) = options(env::args_os()) else {
        eprintln!("{}", fill(Key::Usage, &[&NAME.to_lowercase()]));
        return ExitCode::from(2);
    };
    match run(options, began) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{}", fill(Key::Failed, &[NAME, &e.to_string()]));
            ExitCode::FAILURE
        }
    }
}
