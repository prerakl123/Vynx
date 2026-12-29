//! The editor window.
//!
//! ```text
//! cargo run --release -p editor-app -- [option ...] [folder] [file ...]
//! ```
//!
//! A folder opens as the project. `--no-motion` starts without animations.
//! `--config-dir <folder>` keeps settings, cache and everything remembered in one folder,
//! and `--recovery-dir <folder>` moves only the unsaved work.
//!
//! `--script` runs a timed test in a real window and exits: 5 s still, 5 s of blinking,
//! 200 key presses and 300 scroll steps, then the same keys and steps with a split, and
//! last a terminal that is still, one that prints without pause during 200 key presses in
//! the editor, and the same one stopped. It
//! never saves, never touches the clipboard, and keeps its recovery data in a
//! temporary folder. For each part it prints CPU use, CPU time per step, the time our
//! own code took per step, and memory. CPU and memory need Linux.

// No console window beside the editor on Windows.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod commands;
mod config;
#[cfg(test)]
mod fake_tests;
mod keys;
mod paint;
mod paths;
#[cfg(test)]
mod preset_tests;
mod report;
mod script;
mod session;
mod strings;
mod system;
#[cfg(test)]
mod tests;
mod theme;
#[allow(clippy::all)]
mod ui;

use app::{App, Setup};
use config::Config;
use editor_text::Recovery;
use paths::Paths;
use report::{Report, Watch};
use slint::ComponentHandle;
use std::{
    env,
    error::Error,
    path::{Path, PathBuf},
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};
use strings::{Key, fill};

/// Files that take longer to read appear after the window.
const PATIENCE: Duration = Duration::from_millis(30);

/// The product name. It must not be written anywhere else in the code.
pub const NAME: &str = "Vynx";

struct Options {
    files: Vec<PathBuf>,
    config: Option<PathBuf>,
    recovery: Option<PathBuf>,
    motion: bool,
    script: bool,
}

fn options(args: impl Iterator<Item = std::ffi::OsString>) -> Option<Options> {
    let mut options =
        Options { files: Vec::new(), config: None, recovery: None, motion: true, script: false };
    let mut args = args.skip(1);
    let mut only_files = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--") if !only_files => only_files = true,
            Some("--config-dir") if !only_files => options.config = Some(args.next()?.into()),
            Some("--recovery-dir") if !only_files => options.recovery = Some(args.next()?.into()),
            Some("--no-motion") if !only_files => options.motion = false,
            Some("--script") if !only_files => options.script = true,
            Some(other) if !only_files && other.starts_with('-') => return None,
            _ => options.files.push(arg.into()),
        }
    }
    Some(options)
}

/// A folder of our own, for tests and for when the usual one cannot be used.
fn temporary_dir() -> PathBuf {
    env::temp_dir().join(format!("{}-{}", NAME.to_lowercase(), std::process::id()))
}

/// Opens the recovery folder, or a temporary one that the status line must mention.
fn open_recovery(wanted: Option<&Path>) -> Result<(Recovery, Option<PathBuf>), Box<dyn Error>> {
    if let Some(Ok(recovery)) = wanted.map(Recovery::open) {
        return Ok((recovery, None));
    }
    let dir = temporary_dir();
    Ok((Recovery::open(&dir)?, Some(dir)))
}

/// Takes the first folder out of the files.
fn project(files: &mut Vec<PathBuf>) -> Option<PathBuf> {
    let n = files.iter().position(|f| f.is_dir())?;
    let folder = files.remove(n);
    Some(std::path::absolute(&folder).unwrap_or(folder))
}

fn run(mut options: Options, began: Instant) -> Result<(), Box<dyn Error>> {
    let watch = Watch(began);
    let temporary = temporary_dir();
    let paths = match (&options.config, options.script) {
        (Some(dir), _) => Paths::inside(&std::path::absolute(dir)?),
        // A measurement must not depend on personal settings, or change anything.
        (None, true) => Paths::inside(&temporary),
        (None, false) => Paths::usual().unwrap_or_else(|| Paths::inside(&temporary)),
    };
    let project = project(&mut options.files);
    // Reading the settings and finding fonts take a while, so they go beside the rest.
    let config = {
        let (paths, project) = (paths.clone(), project.clone());
        thread::spawn(move || {
            let (config, steps, files) = Config::load(paths, project, watch);
            let applied = config.applied();
            (config, applied, steps, files)
        })
    };
    let fonts = thread::spawn(move || {
        let mut steps = Vec::new();
        (watch.step(&mut steps, Key::StepFonts, true, cosmic_text::FontSystem::new), steps)
    });
    let mut steps = Vec::new();
    watch.step(&mut steps, Key::StepDisplay, false, || {
        slint::BackendSelector::new().backend_name("winit".into()).renderer_name("software".into()).select()
    })?;
    let wanted = match options.recovery {
        Some(dir) => dir,
        None if options.script => temporary.join("recovery"),
        None => paths.recovery(),
    };
    let (recovery, elsewhere) =
        watch.step(&mut steps, Key::StepRecovery, false, || open_recovery(Some(&wanted)))?;
    let ui = watch.step(&mut steps, Key::StepWindow, false, ui::Shell::new)?;
    if options.script {
        ui.window().set_size(slint::LogicalSize::new(1366.0, 768.0));
    } else {
        ui.window().set_size(slint::LogicalSize::new(1100.0, 720.0));
    }
    let failed = |_| "a thread of the start failed";
    let (config, applied, config_steps, files) = config.join().map_err(failed)?;
    let (fonts, font_steps) = fonts.join().map_err(failed)?;
    steps.extend(config_steps.into_iter().chain(font_steps));
    let from = began.elapsed();
    let setup = Setup {
        paths,
        project,
        config,
        applied,
        fonts,
        recovery,
        files: options.files,
        motion: (!options.motion).then_some(false),
        clock: Box::new(move || began.elapsed()),
        patience: PATIENCE,
        report: Report { steps, files, drawn: None },
        launch: if options.script { script::launch(&temporary) } else { app::Launch::default() },
    };
    let app = App::start(&ui, setup);
    app.borrow_mut().report.add(Key::StepConnect, from, began.elapsed(), false);
    if let Some(dir) = elsewhere {
        let warning = fill(Key::RecoveryElsewhere, &[&dir.to_string_lossy()]);
        app.borrow_mut().warn(warning);
    }
    // The timed test must measure the same on every machine.
    if !options.script {
        app.borrow_mut().follow_system(system::reduced_motion);
    }
    let script = options.script.then(|| script::start(&app, began));
    ui.run()?;
    drop(script);
    // What is left to do needs no window.
    let _ = ui.hide();
    app.borrow_mut().finish();
    // The recovery thread finishes writing when the last user of it is gone.
    drop(app);
    if options.script {
        let _ = std::fs::remove_dir_all(temporary);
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
