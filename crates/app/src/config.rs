//! Settings, shortcuts and theme together. A [`Config`] reads files, so after the start
//! it only works on other threads; the window keeps the [`Applied`] result.

use crate::{
    paths::{Paths, project_settings},
    report::{Step, Watch},
    strings::{self, Key},
    theme::Theme,
};
use editor_settings::{
    Context, Cost, Error, Keymap, KeymapSources, Language, Layer, LoadedLanguage, Platform, Problem,
    ProblemKind, Schema, Settings, Sources, Theme as Named, Value,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum CursorStyle {
    Bar,
    Block,
    Underline,
    Outline,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Numbers {
    On,
    Off,
    Relative,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Autosave {
    Off,
    AfterDelay,
    OnFocusChange,
}

/// The settings that the window uses, looked up once.
#[derive(Clone, PartialEq, Debug)]
pub struct Prefs {
    pub font: String,
    pub size: f32,
    /// A multiple of the size.
    pub line_height: f32,
    pub tab: usize,
    pub spaces: bool,
    pub numbers: Numbers,
    pub cursor: CursorStyle,
    pub cursor_width: f32,
    pub blink: bool,
    pub glide: bool,
    /// Smear the cursor on long jumps.
    pub stretch: bool,
    pub motion: bool,
    /// Someone set it, so it counts whatever the system says.
    pub motion_chosen: bool,
    pub autosave: Autosave,
    pub trailing_newline: bool,
    /// Empty for the usual one of the system.
    pub shell: String,
    pub history: usize,
    /// 0 for the size of the editor text.
    pub terminal_size: f32,
    pub clipboard_write: bool,
}

impl Prefs {
    fn new(settings: &Settings) -> Self {
        // Every one of these is declared with this type, so the fallbacks are never used.
        let get = |id: &str| settings.get(id, Context::default());
        let chosen =
            |id| settings.explain(id, Context::default()).is_some_and(|e| e.winner != Layer::Default);
        let yes = |id| get(id).and_then(Value::as_bool).unwrap_or(true);
        let number = |id| get(id).and_then(Value::as_float).unwrap_or(1.0) as f32;
        let text = |id| get(id).and_then(Value::as_str).unwrap_or_default();
        Self {
            font: text("editor.font_family").into(),
            size: number("editor.font_size"),
            line_height: number("editor.line_height"),
            tab: number("editor.tab_size") as usize,
            spaces: yes("editor.insert_spaces"),
            numbers: match text("editor.line_numbers") {
                "off" => Numbers::Off,
                "relative" => Numbers::Relative,
                _ => Numbers::On,
            },
            cursor: match text("cursor.style") {
                "block" => CursorStyle::Block,
                "underline" => CursorStyle::Underline,
                "outline" => CursorStyle::Outline,
                _ => CursorStyle::Bar,
            },
            cursor_width: number("cursor.width"),
            blink: yes("cursor.blink"),
            glide: yes("cursor.glide"),
            stretch: yes("cursor.stretch"),
            motion: yes("motion.enabled") && text("performance.preset") != "saver",
            motion_chosen: chosen("motion.enabled"),
            autosave: match text("files.autosave") {
                "after_delay" => Autosave::AfterDelay,
                "on_focus_change" => Autosave::OnFocusChange,
                _ => Autosave::Off,
            },
            trailing_newline: yes("files.trailing_newline"),
            shell: text("terminal.shell").into(),
            history: number("terminal.history_lines") as usize,
            terminal_size: number("terminal.font_size"),
            clipboard_write: get("terminal.clipboard_write").and_then(Value::as_bool).unwrap_or(false),
        }
    }
}

/// What the window needs from the files.
#[derive(Clone)]
pub struct Applied {
    pub prefs: Prefs,
    /// The display language pack; `None` for English.
    pub language: Option<Arc<Language>>,
    /// The shortcut preset in use.
    pub preset: String,
    pub keymap: Arc<Keymap>,
    pub theme: Arc<Theme>,
    pub problems: Arc<Vec<Problem>>,
    /// The project wants something that it may only do once trusted.
    pub wants_trust: bool,
    /// The names of all themes.
    pub themes: Arc<Vec<String>>,
    /// Settings files that do not exist yet.
    pub missing: Vec<PathBuf>,
}

pub enum Change {
    /// The files may have changed.
    Reload,
    Set(&'static str, Value),
    Trust(bool),
}

pub struct Config {
    paths: Paths,
    project: Option<PathBuf>,
    settings: Settings,
    keymap: Arc<Keymap>,
    /// The preset it was made from.
    preset: String,
    theme: Arc<Theme>,
    theme_problems: Vec<Problem>,
    /// The pack wanted, empty for English; what it gave, and what is wrong with it.
    language_name: String,
    language: Option<Arc<Language>>,
    language_problems: Vec<Problem>,
    trusted: bool,
}

impl Config {
    pub fn load(paths: Paths, project: Option<PathBuf>, watch: Watch) -> (Self, Vec<Step>, Vec<Cost>) {
        let mut steps = Vec::with_capacity(3);
        let mut files = Vec::with_capacity(8);
        let trusted = project.as_deref().is_some_and(|p| is_trusted(&paths, p));
        let settings = watch.step(&mut steps, Key::StepSettings, true, || {
            let sources = Sources {
                user: Some(paths.settings()),
                machine: Some(paths.machine()),
                project: project.as_deref().map(project_settings),
                cache: Some(paths.settings_cache(project.as_deref())),
                ..Sources::default()
            };
            Settings::load(Schema::builtin(), sources, trusted)
        });
        files.extend(settings.costs());
        let preset = setting_text(&settings, "keys.preset");
        let keymap = watch.step(&mut steps, Key::StepKeymap, true, || keymap(&paths, &preset));
        files.extend_from_slice(keymap.costs());
        let theme = watch.step(&mut steps, Key::StepTheme, true, || {
            let name = theme_name(&settings);
            Named::load(&name, Some(&paths.themes()), Some(&paths.theme_cache()))
        });
        files.extend(theme.costs);
        let mut language = (None, Vec::new());
        let wanted = language_name(&settings);
        if !wanted.is_empty() {
            let loaded = watch.step(&mut steps, Key::StepLanguage, true, || load_language(&paths, &wanted));
            files.extend(loaded.costs);
            language = (loaded.language.map(Arc::new), loaded.problems);
        }
        let config = Self {
            language: language.0,
            language_problems: language.1,
            language_name: wanted,
            settings,
            keymap: Arc::new(keymap),
            preset,
            theme: Arc::new((&theme.theme).into()),
            theme_problems: theme.problems,
            paths,
            project,
            trusted,
        };
        (config, steps, files)
    }

    #[cfg(test)]
    pub fn text(&self, id: &str) -> String {
        self.settings.get(id, Context::default()).and_then(Value::as_str).unwrap_or_default().into()
    }

    /// Looks for theme files, so it is as slow as the rest.
    pub fn applied(&self) -> Applied {
        let mut problems = self.settings.problems();
        let wants_trust = problems.iter().any(|p| p.kind == ProblemKind::NeedsTrust);
        // That one is a question, not a mistake.
        problems.retain(|p| p.kind != ProblemKind::NeedsTrust);
        problems.extend(self.keymap.problems().iter().cloned());
        problems.extend(self.theme_problems.iter().cloned());
        problems.extend(self.language_problems.iter().cloned());
        let missing = self.settings.costs().chain(self.keymap.costs().iter().cloned());
        let missing = missing.filter(|c| !c.exists).map(|c| c.file).collect();
        Applied {
            prefs: Prefs::new(&self.settings),
            language: self.language.clone(),
            preset: self.preset.clone(),
            keymap: self.keymap.clone(),
            theme: self.theme.clone(),
            problems: Arc::new(problems),
            wants_trust,
            themes: Arc::new(theme_names(&self.paths)),
            missing,
        }
    }

    /// Slow: it writes and reads files.
    pub fn change(&mut self, change: Change) -> Result<(), Error> {
        match change {
            Change::Set(id, value) => {
                self.settings.set(id, Some(value), None)?;
                if self.preset != setting_text(&self.settings, "keys.preset") {
                    self.load_keymap();
                }
                if self.language_name != language_name(&self.settings) {
                    self.load_language();
                }
                // Nothing else can have changed the theme file, so look only at the name.
                if self.theme.name != theme_name(&self.settings) {
                    self.load_theme();
                }
            }
            Change::Trust(trusted) => {
                let Some(project) = &self.project else { return Ok(()) };
                set_trusted(&self.paths, project, trusted).map_err(Error::Io)?;
                self.trusted = trusted;
                self.settings.set_trusted(trusted);
            }
            Change::Reload => {
                self.settings.reload();
                self.load_keymap();
                self.load_theme();
                self.load_language();
            }
        }
        Ok(())
    }

    fn load_keymap(&mut self) {
        self.preset = setting_text(&self.settings, "keys.preset");
        let new = keymap(&self.paths, &self.preset);
        if new.bindings() != self.keymap.bindings() || new.problems() != self.keymap.problems() {
            self.keymap = Arc::new(new);
        }
    }

    fn load_language(&mut self) {
        self.language_name = language_name(&self.settings);
        let (new, problems) = match &*self.language_name {
            "" => (None, Vec::new()),
            name => {
                let loaded = load_language(&self.paths, name);
                (loaded.language, loaded.problems)
            }
        };
        if new.as_ref() != self.language.as_deref() {
            self.language = new.map(Arc::new);
        }
        self.language_problems = problems;
    }

    fn load_theme(&mut self) {
        let loaded = load_theme(&self.paths, &theme_name(&self.settings));
        if loaded.0 != *self.theme {
            self.theme = Arc::new(loaded.0);
        }
        self.theme_problems = loaded.1;
    }
}

fn setting_text(settings: &Settings, id: &str) -> String {
    let value = settings.get(id, Context::default()).and_then(Value::as_str);
    value.unwrap_or_default().to_owned()
}

fn theme_name(settings: &Settings) -> String {
    setting_text(settings, "appearance.theme")
}

/// Empty for English, which is built in and needs no file.
fn language_name(settings: &Settings) -> String {
    let name = setting_text(settings, "appearance.display_language");
    if name == "en" { String::new() } else { name }
}

fn load_language(paths: &Paths, name: &str) -> LoadedLanguage {
    Language::load(name, &paths.languages(), Some(&paths.language_cache()), &strings::known())
}

pub fn load_theme(paths: &Paths, name: &str) -> (Theme, Vec<Problem>) {
    let loaded = Named::load(name, Some(&paths.themes()), Some(&paths.theme_cache()));
    ((&loaded.theme).into(), loaded.problems)
}

fn keymap(paths: &Paths, preset: &str) -> Keymap {
    let sources = KeymapSources {
        name: preset.into(),
        user: Some(paths.keys()),
        cache: Some(paths.keys_cache()),
        ..KeymapSources::default()
    };
    Keymap::load(Platform::current(), &sources)
}

/// The names of all themes: the built-in ones, then the user's own.
fn theme_names(paths: &Paths) -> Vec<String> {
    let mut names: Vec<String> = Named::builtin_names().map(str::to_owned).collect();
    let files = fs::read_dir(paths.themes()).into_iter().flatten().flatten();
    let mut own: Vec<String> = files
        .filter_map(|f| f.file_name().to_str()?.strip_suffix(".toml").map(str::to_owned))
        .filter(|name| !names.contains(name))
        .collect();
    own.sort();
    names.append(&mut own);
    names
}

// Trusted projects are lines in a file of our own. Anything odd means not trusted.

fn is_trusted(paths: &Paths, project: &Path) -> bool {
    let Some(name) = project.to_str().filter(|n| !n.contains('\n')) else { return false };
    fs::read_to_string(paths.trusted()).is_ok_and(|all| all.lines().any(|line| line == name))
}

fn set_trusted(paths: &Paths, project: &Path, trusted: bool) -> std::io::Result<()> {
    let name = project.to_str().filter(|n| !n.contains('\n'));
    let name = name.ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidFilename))?;
    let old = match fs::read_to_string(paths.trusted()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
        old => old.unwrap_or_default(),
    };
    let mut lines: Vec<&str> = old.lines().filter(|line| *line != name).collect();
    if trusted {
        lines.push(name);
    }
    lines.push("");
    write_whole(&paths.trusted(), &lines.join("\n"))
}

/// Replaces a file in one step, so that nobody ever reads half of it.
pub fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(text.as_bytes())?;
    file.persist(path)?;
    Ok(())
}
