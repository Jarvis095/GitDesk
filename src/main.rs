#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod accessibility;
mod assistant;
mod branch_path;
mod controls;
mod editors;
mod git;
mod github;
mod icons;
mod compose;
mod instance;
mod links;
mod notify;
mod syntax;
mod update;
mod views;

use views::Landing;

use gpui::{prelude::*, *};
use gpui_component::{
    Root, Theme, ThemeMode,
    input::{InputState, TextareaState},
    slider::{SliderEvent, SliderState},
};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

/// Green and red mean lines added and removed, and nothing else. Each is a light-theme and a
/// dark-theme value: the ink for text, and the fill behind a changed line of a diff.
const ADDED: [u32; 2] = [0x1a7a3d, 0x63c48f];
const REMOVED: [u32; 2] = [0xc04a3a, 0xe88a78];
const ADDED_ROW: [u32; 2] = [0xe3f2e4, 0x142a1c];
const REMOVED_ROW: [u32; 2] = [0xfbe9e4, 0x38201d];
/// Code in a diff: keywords, strings, numbers, types, function names and operators. Neither
/// green nor red, which mean added and removed and nothing else. Each is at least 4.5:1 on an
/// added or removed row.
const KEYWORD: [u32; 2] = [0x7a3e9d, 0xc49bea];
const STRING: [u32; 2] = [0x7a5200, 0xe0b060];
const NUMBER: [u32; 2] = [0x1b5aa6, 0x7fb2ff];
const TYPE: [u32; 2] = [0x00727f, 0x56c8d8];
const FUNCTION: [u32; 2] = [0xa3267a, 0xf08cd0];
const OPERATOR: [u32; 2] = [0x4d5a6a, 0x9aa8b8];
/// How long the open repository waits between fetches nobody asked for.
const BACKGROUND_FETCH: std::time::Duration = std::time::Duration::from_secs(600);
/// How long GitDesk waits between looks at the user's pull requests, for notifications.
const NOTIFY_POLL: std::time::Duration = std::time::Duration::from_secs(120);

/// The Quarry world's rail is ink in both themes: its ground, its quiet ink and its hover.
const RAIL: u32 = 0x191f1c;
const RAIL_QUIET: u32 = 0xb9c2bb;
const RAIL_HOVER: u32 = 0x2b362f;

/// Body text at 100%. The views write every size relative to it.
const BASE_TEXT: f32 = 14.;
/// The text sizes Settings offers, in percent. 0 follows the operating system.
const TEXT_SIZES: [u32; 5] = [0, 100, 112, 125, 150];
/// The chosen text size, in percent; 0 follows the operating system.
static TEXT_SIZE: AtomicU32 = AtomicU32::new(0);

fn text_scale() -> f32 {
    match TEXT_SIZE.load(Ordering::Relaxed) {
        0 => system_text_scale(),
        percent => percent as f32 / 100.,
    }
}

/// The smallest window that still shows a file list beside a diff. It grows with the text,
/// since larger text needs the same room in larger pixels, and stays within the display.
fn min_window(cx: &App) -> Size<Pixels> {
    let scale = text_scale();
    let wanted = size(px(850. * scale), px(560. * scale));
    match cx.primary_display() {
        Some(display) => {
            let room = display.bounds().size;
            size(
                wanted.width.min(room.width * 0.9),
                wanted.height.min(room.height * 0.85),
            )
        }
        None => wanted,
    }
}

/// The transfer meter in the status bar, the one thing in the window that moves. A redraw
/// of the meter is a redraw of the window, so it moves 30 times a second, not at the
/// display's own rate.
struct Meter {
    started: Instant,
    /// Once Git has reported a figure: the percent the fill eases from and to, and when
    /// that ease began.
    fill: Option<(u8, u8, Instant)>,
    /// The system asked for no motion when the transfer started.
    still: bool,
}

impl Meter {
    const FRAME: Duration = Duration::from_millis(33);
    const EASE: Duration = Duration::from_millis(180);
    /// One pass of the block along the track, while Git has not said how far along it is.
    const TRAVEL: Duration = Duration::from_millis(1200);

    /// Whether the next frame differs from this one.
    fn moving(&self) -> bool {
        !self.still
            && self
                .fill
                .is_none_or(|(from, to, since)| from < to && since.elapsed() < Self::EASE)
    }
}

/// Whether the system asks windows to keep still: "Animation effects" off on Windows, "Reduce
/// motion" on macOS, animations off in GNOME. Anything that cannot be read counts as no.
fn reduced_motion() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        };
        let mut animated = windows::core::BOOL(1);
        let read = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut animated).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        read.is_ok() && !animated.as_bool()
    }
    #[cfg(not(windows))]
    {
        // Asked once: each answer costs a short-lived process.
        static STILL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *STILL.get_or_init(|| {
            let (program, args, still) = if cfg!(target_os = "macos") {
                ("defaults", &["read", "com.apple.universalaccess", "reduceMotion"][..], "1")
            } else {
                (
                    "gsettings",
                    &["get", "org.gnome.desktop.interface", "enable-animations"][..],
                    "false",
                )
            };
            std::process::Command::new(program)
                .args(args)
                .output()
                .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == still)
        })
    }
}

/// Windows' Accessibility > Text size, from 100% to 225%. Other systems scale text with the
/// display, which GPUI already follows, so they report 100%.
/// Sets a text value under HKEY_CURRENT_USER, making the key when it is missing. Without a
/// name, it sets the key's default value.
#[cfg(windows)]
fn set_user_registry(key: &str, name: Option<&str>, value: &str) -> git::Result<()> {
    use windows::{
        Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
        core::{HSTRING, PCWSTR},
    };
    let data: Vec<u16> = value.encode_utf16().chain([0]).collect();
    let name = name.map(HSTRING::from);
    let name = name.as_ref().map_or(PCWSTR::null(), |name| PCWSTR(name.as_ptr()));
    let bytes = (data.len() * 2) as u32;
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), name, REG_SZ.0, Some(data.as_ptr().cast()), bytes)
    }
    .ok()
    .map_err(|error| error.to_string())
}

fn system_text_scale() -> f32 {
    #[cfg(windows)]
    {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
        let mut percent = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let found = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                windows::core::w!("Software\\Microsoft\\Accessibility"),
                windows::core::w!("TextScaleFactor"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut percent).cast()),
                Some(&mut size),
            )
        };
        if found.is_ok() {
            return (percent as f32 / 100.).clamp(1., 2.25);
        }
    }
    1.
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Appearance {
    Light,
    Dark,
    #[default]
    System,
}

impl Appearance {
    fn label(self) -> &'static str {
        match self {
            Self::Light => "Light",
            Self::Dark => "Dark",
            Self::System => "System Default",
        }
    }

    fn stored(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
            Self::System => "system",
        }
    }

    fn from_value(value: &str) -> Self {
        match value.trim() {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }

    fn apply(self, window: &mut Window, cx: &mut App) {
        match self {
            Self::Light => Theme::change(ThemeMode::Light, Some(window), cx),
            Self::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
            Self::System => Theme::sync_system_appearance(Some(window), cx),
        }
        // `update` also carries these colours to the tokens the controls paint from.
        Theme::update(cx, |theme| {
            let dark = theme.is_dark();
            // Quarry: warm paper in the light theme, a green-charcoal inversion in the dark, with
            // one teal marking every action that matters. Added and removed mean green and red.
            theme.font_family = "Archivo".into();
            theme.mono_font_family = "Spline Sans Mono".into();
            theme.font_size = px(BASE_TEXT * text_scale());
            theme.radius = px(8.);
            theme.background = rgb(if dark { 0x121814 } else { 0xf4f3ee }).into();
            theme.foreground = rgb(if dark { 0xe8efea } else { 0x191f1c }).into();
            theme.muted = rgb(if dark { 0x1a231e } else { 0xe9e7de }).into();
            theme.muted_foreground = rgb(if dark { 0x9aa69e } else { 0x66716a }).into();
            theme.border = rgb(if dark { 0x2e3a32 } else { 0xe0ded5 }).into();
            theme.input = rgb(if dark { 0x66756b } else { 0x8c9189 }).into();
            theme.accent = rgb(if dark { 0x1d2b23 } else { 0xe0f0e8 }).into();
            theme.accent_foreground = theme.foreground;
            theme.secondary = theme.muted;
            theme.secondary_foreground = theme.foreground;
            theme.secondary_hover = theme.accent;
            theme.secondary_active = theme.border;
            theme.success = rgb(ADDED[usize::from(dark)]).into();
            theme.danger = rgb(REMOVED[usize::from(dark)]).into();
            theme.primary = rgb(if dark { 0x2fbf8f } else { 0x0e8a60 }).into();
            theme.primary_foreground = rgb(if dark { 0x06231a } else { 0xfffefb }).into();
            theme.primary_hover = rgb(if dark { 0x46d9a4 } else { 0x0a7752 }).into();
            theme.primary_active = rgb(if dark { 0x2aa67c } else { 0x08603f }).into();
            theme.ring = rgb(if dark { 0x2fbf8f } else { 0x0e8a60 }).into();
            // The library's plain button is the bordered one on a pane, and its primary one the teal.
            theme.button = theme.background;
            theme.button_foreground = theme.foreground;
            theme.button_hover = theme.accent;
            theme.button_active = theme.accent;
            theme.button_primary = theme.primary;
            theme.button_primary_foreground = theme.primary_foreground;
            theme.button_primary_hover = theme.primary_hover;
            theme.button_primary_active = theme.primary_active;
            theme.popover = theme.background;
            theme.popover_foreground = theme.foreground;
            theme.scrollbar_mode = gpui_component::scroll::ScrollbarMode::Always;
            theme.scrollbar = theme.background;
            theme.scrollbar_thumb = rgb(if dark { 0x3a453d } else { 0xb9b7ac }).into();
            theme.scrollbar_thumb_hover = theme.foreground;
            theme.caret = theme.foreground;
            theme.selection = theme.ring.opacity(0.28);
        });
    }
}

fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let parent = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let parent = std::env::home_dir().map(|home| home.join("Library/Application Support"));
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let parent = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::home_dir().map(|home| home.join(".config")));
    parent.map(|path| path.join("GitDesk"))
}

fn settings_read(file: &str) -> String {
    config_dir()
        .and_then(|dir| fs::read_to_string(dir.join(file)).ok())
        .unwrap_or_default()
}

fn settings_write(file: &str, value: &str) -> git::Result<()> {
    let dir = config_dir().ok_or("No per-user settings directory is available.")?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let temp = dir.join(format!("{file}.{}.tmp", std::process::id()));
    if let Err(error) = fs::write(&temp, value).and_then(|()| fs::rename(&temp, dir.join(file))) {
        let _ = fs::remove_file(&temp);
        return Err(error.to_string());
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Repositories,
    Changes,
    History,
    Xray,
    Branches,
    PullRequests,
    Settings,
}

impl Page {
    fn label(self) -> &'static str {
        match self {
            Self::Repositories => "Repositories",
            Self::Changes => "Changes",
            Self::History => "History",
            Self::Xray => "X-Ray",
            Self::Branches => "Branches",
            Self::PullRequests => "Pull requests",
            Self::Settings => "Settings",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    Appearance,
    Accounts,
    Git,
    Integrations,
    Updates,
}

#[derive(Clone)]
enum Form {
    NewRepository,
    Clone,
    /// Starts at the given commit, or at HEAD.
    NewBranch(Option<String>),
    RenameBranch(String),
    NewTag(String),
    /// Puts a lost commit back on a new branch.
    RestoreCommit(String),
    NewWorktree,
    /// Gives the worktree at this path another folder name.
    RenameWorktree(String),
    Remote,
    Identity,
    /// Signs in to GitHub with a personal access token.
    Token,
    /// Saves the Anthropic API key that Claude is asked with.
    ClaudeKey,
}

/// The GitHub sign-in as the window knows it.
enum Account {
    /// The saved sign-in is still being looked up.
    Checking,
    SignedOut,
    SignedIn(github::Session),
}

impl Form {
    fn title(&self) -> &'static str {
        match self {
            Self::Token => "Sign in with a token",
            Self::ClaudeKey => "Add an Anthropic API key",
            Self::NewRepository => "New repository",
            Self::Clone => "Clone repository",
            Self::NewBranch(_) => "New branch",
            Self::RenameBranch(_) => "Rename branch",
            Self::NewTag(_) => "Create tag",
            Self::RestoreCommit(_) => "Restore lost commit",
            Self::NewWorktree => "Create worktree",
            Self::RenameWorktree(_) => "Rename worktree",
            Self::Remote => "Change origin URL",
            Self::Identity => "Set repository identity",
        }
    }
    fn fields(&self) -> (&'static str, Option<&'static str>) {
        match self {
            Self::NewRepository => ("Repository name", Some("Parent folder")),
            Self::Clone => ("Repository URL", Some("Destination folder (must be new)")),
            Self::NewBranch(_) | Self::RenameBranch(_) => ("Branch name", None),
            Self::NewTag(_) => ("Tag name", None),
            Self::RestoreCommit(_) => ("Branch name", None),
            Self::NewWorktree => ("New folder path", Some("New branch name")),
            Self::RenameWorktree(_) => ("New folder name", None),
            Self::Remote => ("Remote URL", None),
            Self::Identity => ("Name", Some("Email")),
            Self::Token => ("Personal access token with the repo scope", None),
            Self::ClaudeKey => ("API key", None),
        }
    }
}

#[derive(Default)]
struct Details {
    title: String,
    text: std::rc::Rc<str>,
    conflict: Option<(String, String)>,
    /// The conflicted file as it is on disk now, markers and all.
    working: git::WorkingCopy,
    /// Scroll state of the conflict panes: current side, incoming side, working copy.
    conflict_lists: Option<[ListState; 3]>,
    commit_body: String,
    commit_files: Vec<String>,
    commit_file: Option<String>,
    patch: views::PatchIndex,
    /// A changed picture, before and after.
    images: [Option<std::sync::Arc<Image>>; 2],
    /// Their widths and heights.
    sizes: [Option<(u32, u32)>; 2],
    /// Where the two differ, once it is asked for.
    difference: Option<std::sync::Arc<Image>>,
    /// For a pull request preview: the branch it would go into, and how many commits it brings.
    pull_request: Option<(String, usize)>,
}

impl Details {
    /// Shows a conflicted file: both sides and the file as it stands.
    fn conflict(&mut self, sides: (String, String), working: git::WorkingCopy) {
        self.conflict_lists = Some([&sides.0, &sides.1, &working.text].map(|text| {
            ListState::new(text.lines().count(), ListAlignment::Top, px(64.))
        }));
        self.conflict = Some(sides);
        self.working = working;
    }

    /// Takes the working copy as read again from disk; nothing moves if it is unchanged.
    fn reload_working(&mut self, working: git::WorkingCopy) {
        if self.working != working
            && let Some(lists) = &self.conflict_lists
        {
            lists[2].reset(working.text.lines().count());
            self.working = working;
        }
    }

    fn new(title: String, preview: impl Into<git::Preview>) -> Self {
        let mut preview = preview.into();
        Self {
            title,
            patch: views::PatchIndex::new(&preview),
            sizes: preview
                .images
                .as_ref()
                .map(|sides| sides.each_ref().map(|side| side.as_deref().and_then(views::dimensions)))
                .unwrap_or_default(),
            images: preview
                .images
                .take()
                .unwrap_or_default()
                .map(|side| side.and_then(views::picture)),
            text: preview.text.into(),
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CloneSource {
    GitHub,
    Enterprise,
    Url,
}

/// A question the confirmation dialog is waiting on.
struct Confirm {
    message: String,
    detail: String,
    accept: String,
    /// The repository the question was asked about; the answer is dropped if another is open.
    root: Option<PathBuf>,
    /// Where focus was, so it goes back there when the dialog closes.
    back: Option<FocusHandle>,
    then: Then,
    /// A second way to go on, with the label of its button.
    other: Option<(String, Then)>,
}

type Then = Box<dyn FnOnce(&mut GitDesk, &mut Window, &mut Context<GitDesk>)>;

/// The last merge, cherry-pick, rebase or rewrite, and where the branch was before it.
#[derive(Clone)]
struct Undo {
    root: PathBuf,
    before: String,
    after: String,
    what: &'static str,
}

struct GitDesk {
    page: Page,
    repo: Option<git::Snapshot>,
    recent: Vec<PathBuf>,
    details: Details,
    current_file: Option<(git::FileChange, bool)>,
    /// Rows picked with Ctrl/Cmd-click or Shift-click, as (path, staged). Group actions use
    /// these; the diff still shows `current_file`.
    selected: HashSet<(String, bool)>,
    history_id: Option<String>,
    /// Whether History filters to commits that changed the filter text, and their ids.
    history_search: bool,
    history_hits: Option<Vec<String>>,
    history_task: Option<Task<()>>,
    history_generation: u64,
    /// What X-Ray last found, while it is scanning, or the reason it could not.
    xray: Option<git::Result<git::Xray>>,
    xray_task: Option<Task<()>>,
    /// Secrets in the staged changes, so the commit bar and composer can warn.
    leaks: Vec<git::Secret>,
    /// GitHub's picture of each commit's author, by commit id.
    avatars: std::collections::HashMap<String, std::sync::Arc<Image>>,
    /// The repository and the pushed commit the pictures were asked for, so that each is
    /// asked for once.
    avatars_for: Option<(PathBuf, String)>,
    /// The commits selected together in History, newest first. Empty while one is selected.
    history_run: Vec<String>,
    branch_selection: Option<(String, bool)>,
    stash_selection: Option<String>,
    /// The worktree picked in the Branches list, by its path.
    worktree_selection: Option<String>,
    /// The commit marked bad while the bisect waits for the last good one. Empty once Git
    /// walks, when the list shows the commit to test and the banner asks good or bad.
    bisect_bad: Option<String>,
    account: Account,
    /// Whether an Anthropic API key is saved, which is what offers the things Claude does.
    claude_key: bool,
    /// Whether this GitDesk opens github.com's links for GitHub Desktop. None until known.
    links_caught: Option<bool>,
    /// A link waiting on the clone it led to.
    link: Option<links::Link>,
    /// Whether GitDesk tells the user about their pull requests' checks and reviews.
    notifications: bool,
    /// What has been announced, or was there on the first look, so that it is told once.
    notified: HashSet<String>,
    /// The repositories looked at for notifications at least once.
    watched: HashSet<String>,
    window_active: bool,
    /// What `:emoji:`, `@mention` and `#issue` suggestions are drawn from.
    helpers: compose::Helpers,
    helpers_task: Option<Task<()>>,
    /// Whether the description, rather than the summary, was the last commit field in use.
    composing_description: bool,
    /// Unknown words in the summary (false) and the description (true), as last checked.
    spelling: Vec<(bool, compose::Misspelling)>,
    /// The summary and description that `spelling` was found in.
    spelled: (String, String),
    spell_task: Option<Task<()>>,
    /// How the last look at the sign-in ended: `signed`, `skipped`, or empty on a first run.
    /// It decides whether the window opens on the sign-in screen.
    sign_in_note: String,
    pr_selection: Option<github::PullRequest>,
    pull_requests: Option<git::Result<Vec<github::PullRequest>>>,
    pull_task: Option<Task<()>>,
    /// The repository and branch whose GitHub rules were last asked for.
    rules_for: Option<(String, String)>,
    /// GitHub's rules for that branch, once they have come.
    rules: Option<BranchCheck>,
    rules_task: Option<Task<()>>,
    form: Option<Form>,
    /// The editor chosen in Settings. Without one, the first detected editor is the default.
    editor: Option<PathBuf>,
    /// Editors detected on this machine.
    found: Vec<editors::Editor>,
    /// Every editor the menus offer: `editor` when it was picked by hand, then `found`.
    editors: std::rc::Rc<[editors::Editor]>,
    settings_tab: SettingsTab,
    accounts: Option<git::AccountDetails>,
    account_task: Option<Task<()>>,
    message: Entity<InputState>,
    description: Entity<TextareaState>,
    coauthor: Entity<InputState>,
    show_coauthor: bool,
    filter: Entity<InputState>,
    file_scroll: UniformListScrollHandle,
    history_scroll: UniformListScrollHandle,
    commit_scroll: UniformListScrollHandle,
    /// The branch list on Branches.
    ref_scroll: UniformListScrollHandle,
    field: Entity<InputState>,
    field2: Entity<InputState>,
    clone_source: CloneSource,
    clone_host: Entity<InputState>,
    clone_search: Entity<InputState>,
    clone_repos: Vec<(String, String)>,
    split: bool,
    compact_split: bool,
    more_commit: bool,
    /// The File actions or Commit actions menu that is open, by its button's id.
    menu: Option<&'static str>,
    /// Focus of the open menu's list, and where focus goes back to when the menu closes.
    menu_focus: FocusHandle,
    menu_return: Option<FocusHandle>,
    show_graph: bool,
    show_history_files: bool,
    show_branch_tools: bool,
    form_launcher: Option<FocusHandle>,
    dialog_focus: FocusHandle,
    confirm: Option<Confirm>,
    confirm_focus: FocusHandle,
    /// Held by the whole window, so keys such as Tab reach it when no control has focus.
    window_focus: FocusHandle,
    whitespace: bool,
    /// Diffs show every line of the file, not only those around a change.
    whole_file: bool,
    /// The files the repository being created starts with.
    starter: git::Starter,
    /// GitHub's `.gitignore` templates and licenses for new repositories, once asked for.
    templates: Option<git::Result<(Vec<String>, Vec<(String, String)>)>>,
    templates_task: Option<Task<()>>,
    /// The open menu's scroll, and the entry the arrow keys last moved to.
    menu_scroll: ScrollHandle,
    menu_at: Option<usize>,
    /// How a changed picture is shown, and how far the swipe or onion skin has gone.
    image_view: views::ImageView,
    image_slider: Entity<SliderState>,
    image_task: Option<Task<()>>,
    undo: Option<Undo>,
    /// What the next `mutate` is about to do to the branch, and the commit it starts from.
    undo_pending: Option<(&'static str, String)>,
    appearance: Appearance,
    busy: bool,
    /// Counts started jobs so a background refresh never overwrites newer state.
    generation: u64,
    sync_task: Option<Task<()>>,
    progress: git::Progress,
    /// Present while a fetch, pull, push or clone is the running job.
    meter: Option<Meter>,
    update: update::Status,
    update_task: Option<Task<()>>,
    status: String,
    error: bool,
}

impl GitDesk {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let menu_focus = cx.focus_handle();
        // Focus changes are reported while the frame is being drawn, when nothing can ask
        // for another frame, so both of these act once the frame is done.
        // Opened from the keyboard, a menu takes focus on its list; it goes on to the first
        // action once the list is on screen.
        cx.on_focus_in(&menu_focus, window, |_, window, cx| {
            cx.defer_in(window, |app, window, cx| {
                if app.menu_focus.is_focused(window) {
                    views::step_focus(&app.menu_focus, false, window, cx);
                }
            });
        })
        .detach();
        // Tabbing or clicking away from an open menu closes it.
        cx.on_focus_out(&menu_focus, window, |_, _, window, cx| {
            cx.defer_in(window, |app, window, cx| {
                if !app.menu_focus.contains_focused(window, cx) {
                    app.close_menu(window, cx);
                }
            });
        })
        .detach();
        // The confirmation dialog takes focus on its frame, then hands it to Cancel, so Enter
        // on a question that was not read loses nothing.
        let confirm_focus = cx.focus_handle();
        cx.on_focus_in(&confirm_focus, window, |_, window, cx| {
            cx.defer_in(window, |app, window, cx| {
                if app.confirm_focus.is_focused(window) {
                    views::step_focus(&app.confirm_focus, false, window, cx);
                }
            });
        })
        .detach();
        let appearance = Appearance::from_value(&settings_read("appearance"));
        appearance.apply(window, cx);
        cx.observe_window_appearance(window, |app, window, cx| {
            if app.appearance == Appearance::System {
                app.appearance.apply(window, cx);
            }
        })
        .detach();
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search repositories"));
        let clone_search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find a repository"));
        cx.observe(&clone_search, |_, _, cx| cx.notify()).detach();
        cx.observe(&filter, |app, _, cx| {
            app.search_history(cx);
            cx.notify();
        })
        .detach();
        let message =
            cx.new(|cx| InputState::new(window, cx).placeholder("Summary of these changes"));
        let image_slider = cx.new(|_| SliderState::new().min(0.).max(100.).default_value(50.));
        cx.subscribe(&image_slider, |_, _, _: &SliderEvent, cx| cx.notify()).detach();
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(3)
                .placeholder("Optional description")
        });
        for (field, is_description) in [(message.focus_handle(cx), false), (description.focus_handle(cx), true)] {
            cx.on_focus(&field, window, move |app, _, _| app.composing_description = is_description)
                .detach();
        }
        cx.observe(&message, |app, _, cx| app.composed(cx)).detach();
        cx.observe(&description, |app, _, cx| app.composed(cx)).detach();
        cx.observe_window_activation(window, |app, window, cx| {
            app.window_active = window.is_window_active();
            if app.window_active {
                app.sync(cx);
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(NOTIFY_POLL).await;
                let Ok(wanted) = view.update(cx, |app, _| app.watch_target()) else {
                    break;
                };
                let Some((session, slug)) = wanted else {
                    continue;
                };
                let repository = slug.clone();
                let look = cx.background_executor().spawn(async move { notify::look(&session, &repository) });
                if let Ok(watched) = look.await {
                    let _ = view.update(cx, |app, cx| app.announce(&slug, &watched, cx));
                }
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor().timer(BACKGROUND_FETCH).await;
                let Ok(root) = view.update(cx, |app, _| app.idle_root()) else {
                    break;
                };
                let Some(root) = root else {
                    continue;
                };
                let fetch = cx.background_executor().spawn(async move { git::fetch_quietly(&root) });
                if fetch.await {
                    let _ = view.update(cx, |app, cx| app.sync(cx));
                }
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let found = cx
                .background_executor()
                .spawn(async { editors::detect() })
                .await;
            let _ = view.update(cx, |app, cx| {
                app.found = found;
                app.editors = editors::list(app.editor.as_deref(), &app.found);
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let caught = cx.background_executor().spawn(async { links::renew() }).await;
            let _ = view.update(cx, |app, cx| {
                app.links_caught = Some(caught);
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let saved = cx
                .background_executor()
                .spawn(async { assistant::key(&std::env::temp_dir()).is_some() })
                .await;
            let _ = view.update(cx, |app, cx| {
                app.claude_key = saved;
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let session = cx
                .background_executor()
                .spawn(async { github::session(&std::env::temp_dir()) })
                .await;
            let _ = view.update(cx, |app, cx| {
                app.account = match session {
                    Some(session) => Account::SignedIn(session),
                    None => Account::SignedOut,
                };
                // A sign-in that has gone away since last time is asked for again.
                let note = match (&app.account, app.sign_in_note.as_str()) {
                    (Account::SignedIn(_), _) => "signed",
                    (_, "skipped") => "skipped",
                    _ => "",
                };
                app.note_sign_in(note);
                cx.notify();
            });
        })
        .detach();
        let editor = Some(settings_read("editor"))
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        Self {
            page: Page::Repositories,
            repo: None,
            recent: settings_read("repositories")
                .lines()
                .filter(|line| !line.is_empty())
                .map(PathBuf::from)
                .collect(),
            details: Details::default(),
            current_file: None,
            selected: HashSet::new(),
            history_id: None,
            history_search: false,
            history_hits: None,
            history_task: None,
            history_generation: 0,
            xray: None,
            xray_task: None,
            leaks: Vec::new(),
            history_run: Vec::new(),
            avatars: Default::default(),
            avatars_for: None,
            branch_selection: None,
            stash_selection: None,
            worktree_selection: None,
            bisect_bad: None,
            account: Account::Checking,
            claude_key: false,
            links_caught: None,
            link: None,
            notifications: settings_read("notifications").trim() != "off",
            notified: HashSet::new(),
            watched: HashSet::new(),
            window_active: true,
            helpers: compose::Helpers::default(),
            helpers_task: None,
            composing_description: false,
            spelling: Vec::new(),
            spelled: Default::default(),
            spell_task: None,
            sign_in_note: settings_read("github").trim().to_owned(),
            pr_selection: None,
            pull_requests: None,
            pull_task: None,
            rules_for: None,
            rules: None,
            rules_task: None,
            form: None,
            editors: editors::list(editor.as_deref(), &[]),
            editor,
            found: Vec::new(),
            settings_tab: SettingsTab::Accounts,
            accounts: None,
            account_task: None,
            message,
            description,
            show_coauthor: false,
            coauthor: cx
                .new(|cx| InputState::new(window, cx).placeholder("Name <email@example.com>")),
            filter,
            file_scroll: UniformListScrollHandle::new(),
            history_scroll: UniformListScrollHandle::new(),
            commit_scroll: UniformListScrollHandle::new(),
            ref_scroll: UniformListScrollHandle::new(),
            field: cx.new(|cx| InputState::new(window, cx)),
            clone_search,
            clone_host: cx.new(|cx| InputState::new(window, cx).placeholder("github.example.com")),
            clone_source: CloneSource::Url,
            clone_repos: Vec::new(),
            field2: cx.new(|cx| InputState::new(window, cx)),
            appearance,
            split: true,
            compact_split: false,
            more_commit: false,
            menu: None,
            menu_focus,
            menu_return: None,
            show_graph: false,
            show_history_files: false,
            show_branch_tools: false,
            form_launcher: None,
            dialog_focus: cx.focus_handle(),
            confirm: None,
            confirm_focus,
            window_focus: cx.focus_handle(),
            whitespace: false,
            whole_file: false,
            starter: git::Starter::default(),
            templates: None,
            templates_task: None,
            image_view: views::ImageView::Sides,
            image_slider,
            image_task: None,
            menu_scroll: ScrollHandle::new(),
            menu_at: None,
            undo: None,
            undo_pending: None,
            busy: false,
            generation: 0,
            sync_task: None,
            progress: git::Progress::default(),
            meter: None,
            update: update::Status::default(),
            update_task: None,
            status: "Ready".into(),
            error: false,
        }
    }

    fn set_text_size(&mut self, percent: u32, window: &mut Window, cx: &mut Context<Self>) {
        TEXT_SIZE.store(percent, Ordering::Relaxed);
        self.appearance.apply(window, cx);
        // The window's minimum size is fixed when it opens, so a window now too small for
        // the text is grown here; the new minimum itself applies from the next start.
        let (least, now) = (min_window(cx), window.viewport_size());
        if !window.is_maximized()
            && !window.is_fullscreen()
            && (now.width < least.width || now.height < least.height)
        {
            window.resize(size(now.width.max(least.width), now.height.max(least.height)));
        }
        let _ = settings_write("text-size", &percent.to_string());
        self.report(
            match percent {
                0 => "Text size follows the system.".to_owned(),
                percent => format!("Text size set to {percent}%."),
            },
            false,
            cx,
        );
    }

    fn set_appearance(
        &mut self,
        appearance: Appearance,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.appearance = appearance;
        appearance.apply(window, cx);
        match settings_write("appearance", appearance.stored()) {
            Ok(()) => self.report(
                format!("Appearance set to {}.", appearance.label()),
                false,
                cx,
            ),
            Err(e) => self.report(
                format!("Appearance applied for this session. Could not save it. {e}"),
                true,
                cx,
            ),
        }
    }

    fn report(&mut self, message: impl Into<String>, error: bool, cx: &mut Context<Self>) {
        self.status = message.into();
        self.error = error;
        cx.notify();
    }

    fn job<T: Send + 'static>(
        &mut self,
        label: &str,
        window: &Window,
        cx: &mut Context<Self>,
        task: impl FnOnce() -> git::Result<T> + Send + 'static,
        success: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    ) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.generation += 1;
        git::clear(&self.progress);
        self.report(label, false, cx);
        let task = cx.background_executor().spawn(async move { task() });
        cx.spawn_in(window, async move |view, cx| {
            let result = task.await;
            let _ = view.update_in(cx, |app, window, cx| {
                app.busy = false;
                app.meter = None;
                match result {
                    Ok(value) => success(app, value, window, cx),
                    Err(error) => app.report(error, true, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn root(&self) -> Option<PathBuf> {
        self.repo.as_ref().map(|repo| repo.root.clone())
    }

    fn session(&self) -> Option<github::Session> {
        match &self.account {
            Account::SignedIn(session) => Some(session.clone()),
            _ => None,
        }
    }

    /// `owner/name` of this repository on github.com, read from its origin remote.
    fn github_slug(&self) -> Option<String> {
        github::slug(self.repo.as_ref()?.origin.as_deref()?)
    }

    /// Whether the window shows the sign-in screen instead of its pages.
    fn wants_sign_in(&self) -> bool {
        match self.account {
            Account::SignedIn(_) => false,
            Account::SignedOut => self.sign_in_note != "skipped",
            // Until the lookup answers, a first run already shows the sign-in screen, so the
            // pages do not flash past on the way to it.
            Account::Checking => self.sign_in_note.is_empty(),
        }
    }

    fn note_sign_in(&mut self, note: &str) {
        if self.sign_in_note != note {
            self.sign_in_note = note.to_owned();
            let _ = settings_write("github", note);
        }
    }

    fn sign_in(&mut self, window: &Window, cx: &mut Context<Self>) {
        let directory = std::env::temp_dir();
        self.job(
            "Waiting for the GitHub sign-in window…",
            window,
            cx,
            move || github::sign_in(&directory),
            Self::signed_in,
        );
    }

    fn signed_in(
        &mut self,
        (session, profile): (github::Session, github::Profile),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.account = Account::SignedIn(session);
        self.note_sign_in("signed");
        self.form = None;
        self.field
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.pull_requests = None;
        self.report(
            format!("Signed in to GitHub as {}.", profile.0),
            false,
            cx,
        );
        self.refresh_accounts(cx);
        if self.page == Page::PullRequests {
            self.load_pulls(window, cx);
        }
    }

    fn forget_claude_key(&mut self, window: &Window, cx: &mut Context<Self>) {
        let directory = std::env::temp_dir();
        self.job(
            "Removing the API key…",
            window,
            cx,
            move || assistant::forget_key(&directory),
            |app, (), _, cx| {
                app.claude_key = false;
                app.report("The Anthropic API key was removed.", false, cx);
            },
        );
    }

    /// Asks Claude for a commit message for the staged changes and puts it in the composer.
    /// A message already typed there is only replaced on a yes.
    fn write_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = !self.message.read(cx).value().trim().is_empty()
            || !self.description.read(cx).value().trim().is_empty();
        if typed {
            self.ask(
                "Replace the message you wrote?",
                "Claude writes a new summary and description from the staged changes.",
                "Replace",
                window,
                cx,
                |app, window, cx| app.ask_for_message(window, cx),
            );
        } else {
            self.ask_for_message(window, cx);
        }
    }

    fn ask_for_message(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.root() else {
            return;
        };
        self.job(
            "Asking Claude for a commit message…",
            window,
            cx,
            move || assistant::commit_message(&root),
            |app, message, window, cx| {
                app.message
                    .update(cx, |input, cx| input.set_value(message.summary, window, cx));
                app.description
                    .update(cx, |input, cx| input.set_value(message.description, window, cx));
                app.report(
                    if message.shortened {
                        "Claude wrote the message from the start of the changes: they were too long to send whole."
                    } else {
                        "Claude wrote the message. Read it before you commit."
                    },
                    false,
                    cx,
                );
            },
        );
    }

    /// Asks Claude how to resolve a conflicted file, then asks before writing the answer.
    fn suggest_resolution(&mut self, path: String, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.root() else {
            return;
        };
        let file = path.clone();
        self.job(
            "Asking Claude how to resolve this file…",
            window,
            cx,
            move || Ok((assistant::resolution(&root, &file)?, root)),
            move |app, (suggestion, root), window, cx| {
                app.report("Ready", false, cx);
                let detail = format!(
                    "{} The file is rewritten but not staged, so you can read it before you mark it resolved.",
                    suggestion.explanation
                );
                let message = format!("Apply Claude's resolution to {path}?");
                app.ask(&message, &detail, "Apply", window, cx, move |app, window, cx| {
                    let target = root.join(&path);
                    // An editor may have changed the file while Claude worked on the old one.
                    let written = match std::fs::read_to_string(&target) {
                        Ok(now) if now == suggestion.original => {
                            std::fs::write(&target, &suggestion.resolved)
                                .map_err(|error| error.to_string())
                        }
                        _ => Err("The file changed while Claude was working on it. Ask again.".into()),
                    };
                    match (written, app.current_file.clone()) {
                        (Err(error), _) => app.report(error, true, cx),
                        (Ok(()), Some((file, staged))) => app.select_file(file, staged, window, cx),
                        (Ok(()), None) => app.report("The file was rewritten.", false, cx),
                    }
                });
            },
        );
    }

    fn skip_sign_in(&mut self, cx: &mut Context<Self>) {
        self.note_sign_in("skipped");
        self.report("Ready", false, cx);
    }

    fn sign_out(&mut self, login: String, window: &Window, cx: &mut Context<Self>) {
        let directory = std::env::temp_dir();
        self.job(
            "Signing out of GitHub…",
            window,
            cx,
            move || {
                github::sign_out(&directory, &login)?;
                // GitHub CLI may still hold a sign-in of its own.
                Ok(github::session(&directory))
            },
            |app, session, _, cx| {
                let remaining = session.is_some();
                app.account = session.map_or(Account::SignedOut, Account::SignedIn);
                // Signing out on purpose is not answered with the sign-in screen.
                app.note_sign_in(if remaining { "signed" } else { "skipped" });
                app.pull_requests = None;
                app.pr_selection = None;
                app.report(
                    if remaining {
                        "Signed out of Git's credential manager. GitHub CLI is still signed in."
                    } else {
                        "Signed out of GitHub."
                    },
                    false,
                    cx,
                );
                app.refresh_accounts(cx);
            },
        );
    }

    fn refresh_accounts(&mut self, cx: &mut Context<Self>) {
        self.accounts = None;
        let root = self.root();
        let session = self.session();
        let task = cx.background_executor().spawn(async move {
            let profile = match &session {
                Some(session) => github::profile(session),
                None => Err("Not signed in to GitHub.".to_owned()),
            };
            git::account_details(root.as_deref(), profile)
        });
        self.account_task = Some(cx.spawn(async move |view, cx| {
            let accounts = task.await;
            let _ = view.update(cx, |app, cx| {
                app.accounts = Some(accounts);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_scroll = ScrollHandle::new();
        self.menu_at = None;
        if self.menu.take().is_some() {
            // Closing from inside the menu hands focus back to the button that opened it.
            if self.menu_focus.contains_focused(window, cx)
                && let Some(trigger) = &self.menu_return
            {
                trigger.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn navigate(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        if page == self.page || self.busy {
            return;
        }
        self.page = page;
        if page == Page::History {
            self.commit_scroll = UniformListScrollHandle::new();
            self.load_avatars(window, cx);
        }
        if page == Page::Xray {
            self.load_xray(window, cx);
        }
        if page == Page::Changes {
            self.refresh_leaks(cx);
        }
        if page == Page::History {
            self.search_history(cx);
        }
        self.menu = None;
        if page == Page::Settings && self.settings_tab == SettingsTab::Accounts {
            self.refresh_accounts(cx);
        }
        self.details = Details::default();
        self.current_file = None;
        self.selected.clear();
        self.history_id = None;
        self.history_run.clear();
        self.branch_selection = None;
        self.stash_selection = None;
        self.worktree_selection = None;
        self.bisect_bad = None;
        self.form = None;
        self.filter.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_placeholder(
                match page {
                    Page::Repositories => "Search repositories",
                    Page::Changes => "Filter files",
                    Page::History => "Filter commits",
                    Page::Xray => "Filter findings",
                    Page::Branches => "Filter branches",
                    Page::PullRequests => "Filter pull requests",
                    _ => "Filter",
                },
                window,
                cx,
            );
        });
        if page == Page::PullRequests
            && self.pull_requests.is_none()
            && self.pull_task.is_none()
            && self
                .repo
                .as_ref()
                .is_some_and(|r| r.origin.is_some() || !r.remote.is_empty())
        {
            self.load_pulls(window, cx);
        } else if page == Page::PullRequests
            && let Some(pr) = self.pr_selection.clone()
        {
            self.inspect_pr_checks(&pr, window, cx);
        }
        if let Some(repo) = &self.repo {
            if page == Page::Changes {
                if let Some(file) = repo
                    .files
                    .entries
                    .iter()
                    .find(|f| f.has_conflict())
                    .or(repo.files.entries.first())
                    .cloned()
                {
                    let staged = !file.has_work();
                    self.select_file(file, staged, window, cx);
                }
            } else if page == Page::History {
                if let Some(commit) = repo.commits.first().cloned() {
                    self.select_commit(&commit, window, cx);
                }
            }
        }
        cx.notify();
    }

    fn select_commit(&mut self, commit: &git::Commit, window: &Window, cx: &mut Context<Self>) {
        let sha = commit.id.clone();
        let subject = commit.subject.clone();
        // A bisect waiting for its good end takes the click, instead of showing the commit.
        if self.bisect_bad.take().is_some() {
            self.bisect_pick(sha.clone(), window, cx);
            return;
        }
        self.history_id = Some(sha);
        self.history_run.clear();
        self.load_selection(subject, String::new(), window, cx);
    }

    /// Adds a commit to History's selection, or takes it out, as a click with Ctrl held does.
    /// Commits apart from each other can be picked or squashed together, but have no one diff.
    fn toggle_commit(&mut self, id: &str, window: &Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else {
            return;
        };
        let mut picked: Vec<String> = if self.history_run.is_empty() {
            self.history_id.iter().cloned().collect()
        } else {
            self.history_run.clone()
        };
        match picked.iter().position(|chosen| chosen == id) {
            Some(at) => drop(picked.remove(at)),
            None => picked.push(id.to_owned()),
        }
        // Newest first, as History lists them.
        picked.sort_by_key(|chosen| repo.commits.iter().position(|commit| commit.id == *chosen));
        let commit = |id: &str| repo.commits.iter().find(|commit| commit.id == id).cloned();
        match picked.as_slice() {
            [] => {}
            [one] => {
                if let Some(commit) = commit(one) {
                    self.select_commit(&commit, window, cx);
                }
            }
            [newest, .., oldest] if repo.run(newest, oldest).as_ref() == Some(&picked) => {
                let (newest, oldest) = (newest.clone(), oldest.clone());
                self.select_run(&newest, &oldest, window, cx);
            }
            _ => {
                if !picked.contains(self.history_id.as_ref().unwrap_or(&String::new())) {
                    self.history_id = picked.first().cloned();
                }
                self.history_run = picked;
                self.details = Details::default();
                cx.notify();
            }
        }
    }

    /// Moves or squashes commits dropped onto `target` in History.
    fn drop_commits(&mut self, ids: &[String], target: &str, landing: Landing, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else {
            return;
        };
        if ids.iter().any(|id| id == target) {
            return;
        }
        if !ids.iter().chain([&target.to_owned()]).all(|id| repo.own(id)) {
            let refusal = "Only commits that are not pushed yet, with no merge among them, can be moved or combined.";
            self.report(refusal, true, cx);
            return;
        }
        let plan = match landing {
            Landing::Into => repo.squash_into(target, ids),
            Landing::Above => repo.place(ids, target, true),
            Landing::Below => repo.place(ids, target, false),
        };
        // Dropped where they already are.
        let Some(plan) = plan else {
            return;
        };
        if landing != Landing::Into {
            self.undoable("move");
            self.mutate("Rewriting commits…", window, cx, move |root| git::apply_rewrite(root, &plan));
            return;
        }
        let subject = repo.commits.iter().find(|commit| commit.id == target).map(|commit| commit.subject.clone());
        let what = if ids.len() == 1 { "this commit".to_owned() } else { format!("{} commits", ids.len()) };
        let question = format!("Squash {what} into “{}”?", subject.unwrap_or_default());
        let detail = "Their messages are joined. This rewrites commits that are not pushed yet. Uncommitted work is kept.";
        self.ask(&question, detail, "Continue", window, cx, move |app, window, cx| {
            app.undoable("squash");
            app.mutate("Rewriting commits…", window, cx, move |root| git::apply_rewrite(root, &plan))
        });
    }

    /// Selects every commit from `from` to `to`, to show and handle them as one change.
    fn select_run(&mut self, from: &str, to: &str, window: &Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else {
            return;
        };
        let Some(run) = repo.run(from, to).filter(|run| run.len() > 1) else {
            // The same commit twice is no run, and neither is history that forks or joins.
            if from != to {
                let refusal = "Only commits that follow one another can be selected together.";
                self.report(refusal, true, cx);
            }
            return;
        };
        let subjects: Vec<_> = repo
            .commits
            .iter()
            .filter(|commit| run.contains(&commit.id))
            .map(|commit| commit.subject.as_str())
            .collect();
        let (title, body) = (format!("{} commits", run.len()), subjects.join("\n"));
        self.history_run = run;
        self.load_selection(title, body, window, cx);
    }

    /// What Git is asked for to show History's selection, and the two sides of that change:
    /// one commit, or the difference from before the oldest commit of a run to its newest.
    fn history_command(&self) -> Option<(Vec<String>, [String; 2])> {
        let (Some(newest), Some(oldest)) = (self.history_run.first(), self.history_run.last()) else {
            let sha = self.history_id.clone()?;
            return Some((vec!["show".into(), sha.clone()], [format!("{sha}^"), sha]));
        };
        // Commits apart from each other are no one change.
        let repo = self.repo.as_ref()?;
        repo.run(newest, oldest).filter(|run| *run == self.history_run)?;
        let commits = &repo.commits;
        let before = commits.iter().find(|commit| commit.id == *oldest)?.parents.first();
        let before = before.map_or(git::EMPTY_TREE, String::as_str).to_owned();
        Some((vec!["diff".into(), before.clone(), newest.clone()], [before, newest.clone()]))
    }

    /// Loads the files of History's selection and the patch of the first. `body` stands in
    /// for a commit's own description when the selection is not one commit.
    fn load_selection(&mut self, title: String, body: String, window: &Window, cx: &mut Context<Self>) {
        let (Some(root), Some((command, [before, after]))) = (self.root(), self.history_command())
        else {
            return;
        };
        self.history_scroll = UniformListScrollHandle::new();
        self.show_history_files = false;
        self.details = Details::default();
        let whole = self.whole_file;
        self.job(
            "Loading commit…",
            window,
            cx,
            move || {
                let command: Vec<_> = command.iter().map(String::as_str).collect();
                let listing = ["--format=", "--name-only", "--no-renames", "-z"];
                let names = git::git(&root, &[&command[..], &listing].concat())?;
                let files: Vec<_> = names
                    .split_terminator('\0')
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                let mut args = command.clone();
                args.extend([
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-renames",
                    "--no-color",
                    git::SUBMODULE_LOG,
                    "--format=%b%x00",
                ]);
                if whole {
                    args.push(git::WHOLE_FILE);
                }
                args.push("--");
                if let Some(file) = files.first() {
                    args.push(file);
                }
                let mut preview = git::preview(&root, &args)?;
                if let Some(file) = files.first() {
                    preview.images = git::image_sides(&root, file, &before, Some(&after));
                }
                Ok((preview, files))
            },
            move |app, (output, files), _, cx| {
                // A commit's description comes before its patch. A run of commits has none.
                let (own, patch) = output.text.split_once('\0').unwrap_or(("", &output.text));
                let body = if body.is_empty() { own.trim_end().to_owned() } else { body };
                app.details = Details::new(
                    title,
                    git::Preview {
                        text: patch.trim_start_matches('\n').to_owned(),
                        truncated: output.truncated,
                        images: output.images,
                        starts: output.starts,
                    },
                );
                app.details.commit_body = body;
                app.details.commit_file = files.first().cloned();
                app.details.commit_files = files;
                app.report("Ready", false, cx);
            },
        );
    }

    fn select_commit_file(&mut self, path: String, window: &Window, cx: &mut Context<Self>) {
        let (Some(root), Some((command, [before, after]))) = (self.root(), self.history_command())
        else {
            return;
        };
        let context = self.whole_file.then_some(git::WHOLE_FILE);
        self.job(
            "Loading file patch…",
            window,
            cx,
            move || {
                let flags = ["--no-ext-diff", "--no-textconv", "--no-renames", "--no-color"];
                let args: Vec<_> = command
                    .iter()
                    .map(String::as_str)
                    .chain(flags)
                    .chain([git::SUBMODULE_LOG])
                    .chain(context)
                    .chain(["--format=", "--", &path])
                    .collect();
                let mut patch = git::preview(&root, &args)?;
                patch.images = git::image_sides(&root, &path, &before, Some(&after));
                Ok((patch, path))
            },
            |app, (text, path), _, cx| {
                let mut next = Details::new(app.details.title.clone(), text);
                app.show_history_files = false;
                next.commit_file = Some(path);
                next.commit_files = std::mem::take(&mut app.details.commit_files);
                next.commit_body = std::mem::take(&mut app.details.commit_body);
                app.details = next;
                app.report("Ready", false, cx);
            },
        );
    }

    fn use_repo(&mut self, repo: git::Snapshot, window: &mut Window, cx: &mut Context<Self>) {
        self.enter_repo(repo, None, window, cx);
    }

    /// Shows `repo`, on the page `link` asks for when one led here.
    fn enter_repo(
        &mut self,
        repo: git::Snapshot,
        link: Option<links::Link>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = repo
            .root
            .file_name()
            .unwrap_or(repo.root.as_os_str())
            .to_string_lossy();
        window.set_window_title(&format!("GitDesk — {name}"));
        self.recent.retain(|p| p != &repo.root);
        self.recent.insert(0, repo.root.clone());
        self.recent.truncate(24);
        let saved = self.save_recent();
        self.file_scroll = UniformListScrollHandle::new();
        self.repo = Some(repo);
        self.xray = None;
        self.xray_task = None;
        self.leaks.clear();
        self.history_generation += 1;
        self.history_task = None;
        self.history_hits = None;
        self.pull_task = None;
        self.pull_requests = None;
        self.show_branch_tools = false;
        self.pr_selection = None;
        self.form = None;
        self.bisect_bad = None;
        self.page = Page::Repositories;
        let page = match &link {
            Some(links::Link { pr: Some(_), .. }) => Page::PullRequests,
            Some(links::Link { branch: Some(_), .. }) => Page::Branches,
            _ => Page::Changes,
        };
        self.navigate(page, window, cx);
        match saved {
            Ok(()) => self.report("Repository opened.", false, cx),
            Err(error) => self.report(
                format!("Repository opened. Could not save recent repositories. {error}"),
                true,
                cx,
            ),
        }
        if let Some(link) = link {
            self.apply_link(link, window, cx);
        }
    }

    /// Opens the repository a github.com link names, from the list or by cloning it, and
    /// then its branch or pull request.
    fn follow_link(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = links::parse(text) else {
            self.report("GitDesk opens only links to github.com repositories.", true, cx);
            return;
        };
        if self.busy {
            self.report("GitDesk is busy. Open the link again when it is done.", true, cx);
            return;
        }
        let roots: Vec<_> = self.root().into_iter().chain(self.recent.iter().cloned()).collect();
        let wanted = link.clone();
        self.job(
            "Finding the repository…",
            window,
            cx,
            move || {
                let Some(root) = links::find(&roots, &wanted.slug) else {
                    return Ok(None);
                };
                // GitHub Desktop fetches first, so that a branch pushed a moment ago is there.
                if wanted.branch.is_some() {
                    git::fetch_quietly(&root);
                }
                git::snapshot(&root).map(Some)
            },
            move |app, found, window, cx| match found {
                Some(repo) => app.enter_repo(repo, Some(link), window, cx),
                None => app.offer_clone(link, window, cx),
            },
        );
    }

    /// Fills in the clone form for a linked repository that is not in the list yet.
    fn offer_clone(&mut self, link: links::Link, window: &mut Window, cx: &mut Context<Self>) {
        self.navigate(Page::Repositories, window, cx);
        self.open_form(Form::Clone, window, cx);
        let name = link.slug.rsplit('/').next().unwrap_or(&link.slug).to_owned();
        let address = format!("https://github.com/{}.git", link.slug);
        self.field.update(cx, |input, cx| input.set_value(address, window, cx));
        // Where GitHub Desktop clones to.
        if let Some(home) = std::env::home_dir() {
            let destination = home.join("Documents").join("GitHub").join(&name);
            let destination = destination.display().to_string();
            self.field2.update(cx, |input, cx| input.set_value(destination, window, cx));
        }
        self.report(format!("{} is not in your list. Check where it goes, then clone it.", link.slug), false, cx);
        self.link = Some(link);
    }

    /// Selects the pull request a link names, or switches to its branch.
    fn apply_link(&mut self, link: links::Link, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else {
            return;
        };
        if let Some(number) = link.pr {
            // The list selects the pull request with this number once it has loaded.
            self.pr_selection = Some(github::PullRequest { number, ..Default::default() });
            return;
        }
        let Some(branch) = link.branch.filter(|branch| *branch != repo.branch) else {
            return;
        };
        let tracking = format!("origin/{branch}");
        let args = if repo.local.contains(&branch) {
            ["switch", "--", &branch].map(String::from).to_vec()
        } else if repo.remote.contains(&tracking) {
            ["switch", "--track", "--", &tracking].map(String::from).to_vec()
        } else {
            self.report(format!("Neither this repository nor origin has a branch {branch}."), true, cx);
            return;
        };
        // The local branch, which the switch makes when only origin has it.
        self.branch_selection = Some((branch.clone(), false));
        self.switch_branch(args, branch, window, cx);
    }

    /// Keeps the commit box's helpers current: GitHub's lists for suggestions, loaded the first
    /// time a sign is typed, and the spelling, checked once typing pauses.
    fn composed(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let summary = self.message.read(cx).value().to_string();
        let description = self.description.read(cx).value().to_string();
        let signed = |text: &str| text.contains([':', '@', '#']);
        if (signed(&summary) || signed(&description))
            && self.helpers_task.is_none()
            && let (Some(session), Some(slug)) = (self.session(), self.github_slug())
            && self.helpers.slug != slug
        {
            let work = cx.background_executor().spawn(async move { compose::load(&session, &slug) });
            self.helpers_task = Some(cx.spawn(async move |view, cx| {
                let helpers = work.await;
                let _ = view.update(cx, |app, cx| {
                    app.helpers = helpers;
                    app.helpers_task = None;
                    cx.notify();
                });
            }));
        }
        let texts = (summary, description);
        if texts == self.spelled {
            return;
        }
        self.spelled = texts.clone();
        self.spell_task = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(Duration::from_millis(400)).await;
            let found = cx
                .background_executor()
                .spawn(async move {
                    let (summary, description) = texts;
                    let mut found: Vec<_> = compose::misspelled(&summary).into_iter().map(|word| (false, word)).collect();
                    found.extend(compose::misspelled(&description).into_iter().map(|word| (true, word)));
                    found
                })
                .await;
            let _ = view.update(cx, |app, cx| {
                app.spelling = found;
                cx.notify();
            });
        }));
    }

    /// Puts `text` in place of `range` of the summary or the description, when that range
    /// still holds `was`, and returns to the field.
    fn put(
        &mut self,
        description: bool,
        range: std::ops::Range<usize>,
        was: &str,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        macro_rules! put {
            ($field:expr) => {{
                $field.update(cx, |input, cx| {
                    if input.value().get(range.clone()) == Some(was) {
                        input.set_selected_range(range.clone(), cx);
                        input.replace(text.to_owned(), window, cx);
                    }
                });
                $field.focus_handle(cx).focus(window, cx);
            }};
        }
        if description {
            put!(self.description)
        } else {
            put!(self.message)
        }
    }

    /// The sign-in and the github.com repository to look at for notifications, when they are on.
    fn watch_target(&self) -> Option<(github::Session, String)> {
        if !self.notifications {
            return None;
        }
        Some((self.session()?, self.github_slug()?))
    }

    /// Tells the user what is new on their pull requests in `slug`: in the status bar while
    /// GitDesk is in front, and as a notification while it is not.
    fn announce(&mut self, slug: &str, watched: &[notify::Watched], cx: &mut Context<Self>) {
        let first = self.watched.insert(slug.to_owned());
        for (title, body) in notify::news(watched, &mut self.notified, first) {
            if self.window_active {
                self.report(format!("{title}: {body}"), false, cx);
            } else {
                cx.background_executor()
                    .spawn(async move {
                        let _ = notify::show(&title, &body);
                    })
                    .detach();
            }
        }
    }

    fn set_notifications(&mut self, on: bool, cx: &mut Context<Self>) {
        self.notifications = on;
        let saved = settings_write("notifications", if on { "on" } else { "off" });
        match saved {
            Err(error) => self.report(format!("Could not save the setting. {error}"), true, cx),
            Ok(()) if on => self.report("GitDesk will tell you about your pull requests.", false, cx),
            Ok(()) => self.report("Notifications are off.", false, cx),
        }
    }

    /// Makes this GitDesk the program for github.com's links, or hands them back.
    fn set_links(&mut self, catch: bool, cx: &mut Context<Self>) {
        let work = cx.background_executor().spawn(async move {
            let done = if catch { links::catch() } else { links::release() };
            (done, links::caught())
        });
        cx.spawn(async move |view, cx| {
            let (done, caught) = work.await;
            let _ = view.update(cx, |app, cx| {
                app.links_caught = Some(caught);
                match done {
                    Err(error) => app.report(error, true, cx),
                    Ok(()) if caught => app.report("Open with GitHub Desktop links now open in GitDesk.", false, cx),
                    Ok(()) => app.report("GitDesk no longer opens these links.", false, cx),
                }
            });
        })
        .detach();
    }

    fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !path.exists() {
            // Git alone would report only that the directory name is invalid. Say what
            // happened and offer the way out of a list entry that has rotted.
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            let listed = path.clone();
            self.report(format!("{name} is not on this disk any more."), true, cx);
            self.ask(
                &format!("Remove {name} from the list of repositories?"),
                "The folder no longer exists. Only the list entry goes; nothing on disk changes.",
                "Remove",
                window,
                cx,
                move |app, _, cx| app.remove_recent(&listed, cx),
            );
            return;
        }
        self.job(
            "Opening repository…",
            window,
            cx,
            move || git::snapshot(&path),
            Self::use_repo,
        );
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Git repository".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(mut paths))) = selected.await
                && let Some(path) = paths.pop()
            {
                let _ = view.update_in(cx, |app, window, cx| app.open(path, window, cx));
            }
        })
        .detach();
    }

    fn choose_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: cfg!(target_os = "macos"),
            multiple: false,
            prompt: Some("Choose editor application".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(mut paths))) = selected.await
                && let Some(path) = paths.pop()
            {
                let _ = view.update_in(cx, |app, _, cx| app.set_editor(path, cx));
            }
        })
        .detach();
    }

    /// Makes `path` the editor behind Open in editor and its shortcut.
    fn set_editor(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let Some(value) = path.to_str() else {
            self.report("This application path cannot be saved as text.", true, cx);
            return;
        };
        match settings_write("editor", value) {
            Ok(()) => {
                self.editors = editors::list(Some(&path), &self.found);
                self.editor = Some(path);
                self.report("External editor saved.", false, cx);
            }
            Err(e) => self.report(e, true, cx),
        }
    }

    /// The editor chosen in Settings, or else the first one found on this machine.
    fn default_editor(&self) -> Option<&editors::Editor> {
        self.editors
            .iter()
            .find(|found| Some(&found.path) == self.editor.as_ref())
            .or(self.editors.first())
    }

    /// Opens a file or folder in `editor`, or in the default editor when none is named.
    fn launch_editor(
        &mut self,
        editor: Option<PathBuf>,
        path: PathBuf,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let editor = editor.or_else(|| self.default_editor().map(|found| found.path.clone()));
        let Some(editor) = editor else {
            return self.report(
                "No editor was found. Choose one in Settings → Integrations.",
                true,
                cx,
            );
        };
        self.external("Opening editor…", window, cx, move |root| {
            editors::open(&editor, root, &path).map(|()| String::new())
        });
    }

    fn replace_snapshot(&mut self, mut snapshot: git::Snapshot, cx: &App) {
        if self.page == Page::Changes {
            snapshot.files.filter(self.filter.read(cx).value().as_ref());
        }
        if self
            .repo
            .as_ref()
            .is_some_and(|old| old.origin != snapshot.origin)
        {
            self.pull_task = None;
            self.pull_requests = None;
            self.pr_selection = None;
        }
        if !self.selected.is_empty() {
            let rows: HashSet<(&str, bool)> = snapshot
                .files
                .visible()
                .iter()
                .map(|row| (&snapshot.files.entries[row.index], row.staged))
                .filter(|(file, _)| !file.has_conflict())
                .map(|(file, staged)| (file.path.as_str(), staged))
                .collect();
            self.selected
                .retain(|(path, staged)| rows.contains(&(path.as_str(), *staged)));
        }
        self.repo = Some(snapshot);
    }

    /// Plain click opens the file. Ctrl/Cmd-click adds or removes it from the selection, and
    /// Shift-click selects every row from the open file to this one.
    fn click_file(
        &mut self,
        file: git::FileChange,
        staged: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let modifiers = window.modifiers();
        // A conflicted file is never part of a group: staging it would mark it resolved.
        let group = (modifiers.shift || modifiers.secondary(cx)) && !file.has_conflict();
        let anchor = self
            .current_file
            .as_ref()
            .filter(|(file, _)| !file.has_conflict())
            .map(|(file, staged)| (file.path.clone(), *staged));
        if !group {
            self.selected.clear();
            return self.select_file(file, staged, window, cx);
        }
        let clicked = (file.path, staged);
        let range = self.repo.as_ref().filter(|_| modifiers.shift).and_then(|repo| {
            let rows = repo.files.visible();
            let row = |ix: usize| (&repo.files.entries[rows[ix].index], rows[ix].staged);
            let position = |(path, staged): &(String, bool)| {
                (0..rows.len()).find(|&ix| row(ix).1 == *staged && row(ix).0.path == *path)
            };
            let (from, to) = (position(anchor.as_ref()?)?, position(&clicked)?);
            Some(
                (from.min(to)..=from.max(to))
                    .map(row)
                    .filter(|(file, _)| !file.has_conflict())
                    .map(|(file, staged)| (file.path.clone(), staged))
                    .collect(),
            )
        });
        if let Some(range) = range {
            self.selected = range;
        } else {
            if self.selected.is_empty() {
                self.selected.extend(anchor);
            }
            if !self.selected.remove(&clicked) {
                self.selected.insert(clicked);
            }
        }
        cx.notify();
    }

    /// How many selected rows a group action on this row covers: the selected rows on the same
    /// side when the row is part of a selection of several, otherwise just this row.
    fn group_size(&self, path: &str, staged: bool) -> usize {
        if self.selected.len() > 1 && self.selected.contains(&(path.to_owned(), staged)) {
            self.selected.iter().filter(|row| row.1 == staged).count()
        } else {
            1
        }
    }

    /// The files behind [`Self::group_size`].
    fn group(&self, file: &git::FileChange, staged: bool) -> Vec<git::FileChange> {
        match &self.repo {
            Some(repo) if self.group_size(&file.path, staged) > 1 => repo
                .files
                .entries
                .iter()
                .filter(|entry| self.selected.contains(&(entry.path.clone(), staged)))
                .cloned()
                .collect(),
            _ => vec![file.clone()],
        }
    }

    /// Moves a row, or the selection it belongs to, into the commit or back out of it.
    fn include(
        &mut self,
        file: &git::FileChange,
        staged: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let paths: Vec<String> = self
            .group(file, staged)
            .into_iter()
            .map(|file| file.path)
            .collect();
        let label = match (staged, paths.len()) {
            (true, 1) => "Unstaging file…",
            (true, _) => "Unstaging files…",
            (false, 1) => "Staging file…",
            (false, _) => "Staging files…",
        };
        self.mutate(label, window, cx, move |root| {
            if staged {
                git::unstage(root, &paths)
            } else {
                git::stage(root, &paths)
            }
        });
    }

    /// Starts showing transfer progress until the running job ends, and returns the handle the
    /// job reports through.
    fn watch_progress(&mut self, cx: &mut Context<Self>) -> git::Progress {
        // A job already running keeps the window; this transfer will not start.
        if !self.busy {
            self.meter = Some(Meter {
                started: Instant::now(),
                fill: None,
                still: reduced_motion(),
            });
        }
        let progress = self.progress.clone();
        cx.spawn(async move |view, cx| {
            let mut shown = None;
            // Git is asked a few times a second; while the meter moves, once a frame.
            let mut wait = Duration::from_millis(120);
            let mut moved = false;
            loop {
                cx.background_executor().timer(wait).await;
                let latest = git::latest(&progress);
                let changed = latest != shown;
                shown = latest;
                let percent = shown.as_ref().and_then(|transfer| transfer.percent);
                let running = view.update(cx, |app, cx| {
                    let mut moving = false;
                    if let Some(meter) = &mut app.meter {
                        if changed && let Some(percent) = percent {
                            // Git counts each phase from zero again; the fill starts over
                            // with it instead of running backwards. The figure the fill
                            // already sits on is no news: restarting its ease there would
                            // only hold frames for a motion that never leaves the spot.
                            let same = meter.fill.is_some_and(|(_, to, _)| to == percent);
                            if !same {
                                let reached = meter.fill.map_or(0, |(_, to, _)| to);
                                let from = if percent < reached { 0 } else { reached };
                                meter.fill = Some((from, percent, Instant::now()));
                            }
                        }
                        moving = meter.moving();
                    }
                    // One more frame after the last moving one, to land on the final figure.
                    if changed || moving || moved {
                        cx.notify();
                    }
                    moved = moving;
                    app.busy
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
                wait = if moved { Meter::FRAME } else { Duration::from_millis(120) };
            }
        })
        .detach();
        self.progress.clone()
    }

    /// Runs a Git command that talks to a remote, with its progress in the status bar.
    fn transfer(&mut self, args: &[&str], label: &str, window: &Window, cx: &mut Context<Self>) {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let progress = self.watch_progress(cx);
        self.mutate(label, window, cx, move |root| {
            let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
            args.push("--progress");
            git::transfer(root, &args, &progress)
        });
    }

    fn refresh(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.mutate("Refreshing…", window, cx, |_| Ok(String::new()));
    }

    /// Scans the staged changes again for the warning above Commit.
    fn refresh_leaks(&mut self, cx: &mut Context<Self>) {
        self.leaks = self
            .root()
            .and_then(|root| git::staged_secrets(&root).ok())
            .unwrap_or_default();
        cx.notify();
    }

    /// Runs the pickaxe search in the background when History is filtering by change. Results
    /// from a newer query replace older ones.
    fn search_history(&mut self, cx: &mut Context<Self>) {
        self.history_generation += 1;
        let generation = self.history_generation;
        self.history_task = None;
        self.history_hits = None;
        if !self.history_search || self.page != Page::History {
            return;
        }
        let Some(root) = self.root() else {
            return;
        };
        let needle = self.filter.read(cx).value().to_string();
        if needle.is_empty() {
            self.history_hits = Some(Vec::new());
            return;
        }
        let work = cx.background_executor().spawn(async move {
            git::pickaxe(&root, &needle).unwrap_or_default()
        });
        self.history_task = Some(cx.spawn(async move |view, cx| {
            let ids = work.await;
            let _ = view.update(cx, |app, cx| {
                if app.history_generation != generation {
                    return;
                }
                app.history_task = None;
                app.history_hits = Some(ids);
                cx.notify();
            });
        }));
    }

    /// Turns the change search on or off and runs it again.
    fn toggle_history_search(&mut self, cx: &mut Context<Self>) {
        self.history_search = !self.history_search;
        self.search_history(cx);
        cx.notify();
    }

    /// Reads the repository for X-Ray in the background. A scan already running keeps it.
    fn load_xray(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.root() else {
            return;
        };
        if self.xray_task.is_some() {
            return;
        }
        self.xray = None;
        cx.notify();
        let work = cx.background_executor().spawn(async move { git::xray(&root) });
        self.xray_task = Some(cx.spawn_in(window, async move |view, cx| {
            let report = work.await;
            let _ = view.update_in(cx, |app, window, cx| {
                app.xray = Some(report);
                app.xray_task = None;
                // The scan may find a stale branch or a secret, so the composer is told too.
                app.refresh_leaks(cx);
                let _ = window;
                cx.notify();
            });
        }));
    }

    /// Opens the branch form with a name already in it for a lost commit.
    fn restore_lost(&mut self, lost: &git::Lost, window: &mut Window, cx: &mut Context<Self>) {
        let (id, short) = (lost.id.clone(), lost.short.clone());
        self.open_form(Form::RestoreCommit(id), window, cx);
        self.field.update(cx, |input, cx| {
            input.set_value(format!("recovered-{short}"), window, cx);
        });
    }

    /// Adds a commit to `.git-blame-ignore-revs`, so blame can step over it.
    fn mark_formatting(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.mutate("Marking formatting commit…", window, cx, move |root| {
            git::ignore_revision(root, &id)
        });
    }

    /// Deletes a stale local branch. The tip stays in the reflog, so X-Ray can bring it back.
    fn delete_stale(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let detail = if !self.repo.as_ref().is_some_and(|repo| repo.local.contains(&name)) {
            String::new()
        } else {
            format!("{name} has not moved in three months. Its tip stays recoverable in X-Ray's lost commits.")
        };
        self.ask(
            &format!("Delete branch {name}?"),
            &detail,
            "Delete branch",
            window,
            cx,
            move |app, window, cx| {
                app.mutate("Deleting branch…", window, cx, move |root| {
                    git::git(root, &["branch", "-D", "--", &name])
                })
            },
        );
    }

    /// Forgets worktrees whose folder is gone. Their branches stay.
    fn prune_worktrees(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(
            "Prune the missing worktrees?",
            "Git forgets worktrees whose folder is gone. Their branches stay.",
            "Prune",
            window,
            cx,
            |app, window, cx| {
                app.mutate("Pruning worktrees…", window, cx, |root| {
                    git::git(root, &["worktree", "prune"])
                })
            },
        );
    }

    fn mutate(
        &mut self,
        label: &str,
        window: &Window,
        cx: &mut Context<Self>,
        action: impl FnOnce(&Path) -> git::Result<String> + Send + 'static,
    ) {
        let Some(root) = self.root() else {
            return;
        };
        let undoable = self.undo_pending.take();
        self.job(
            label,
            window,
            cx,
            move || Ok((action(&root), git::snapshot(&root))),
            move |app, (action, snapshot), window, cx| {
                if let Ok(snapshot) = snapshot.as_ref() {
                    app.reselect(snapshot);
                }
                let failure = action
                    .as_ref()
                    .err()
                    .cloned()
                    .or_else(|| snapshot.as_ref().err().cloned());
                if let Ok(snapshot) = snapshot {
                    app.replace_snapshot(snapshot, cx);
                }
                app.refresh_leaks(cx);
                if app.page == Page::Xray {
                    app.xray = None;
                    app.xray_task = None;
                    app.load_xray(window, cx);
                }
                if failure.is_none()
                    && let Some((what, before)) = undoable
                    && let Some(repo) = &app.repo
                    && let Some(head) = repo.commits.first()
                    && head.id != before
                {
                    app.undo = Some(Undo {
                        root: repo.root.clone(),
                        before,
                        after: head.id.clone(),
                        what,
                    });
                }
                if matches!(app.form, Some(Form::Identity))
                    && app.page == Page::Settings
                    && app.settings_tab == SettingsTab::Accounts
                {
                    app.refresh_accounts(cx);
                }
                app.details = Details::default();
                app.history_run.clear();
                app.form = None;
                if let Some(error) = failure {
                    app.report(error.clone(), true, cx);
                    app.offer_fork(&error, window, cx);
                } else {
                    let result = action.unwrap_or_default();
                    if result.trim().is_empty() {
                        app.report("Repository updated.", false, cx);
                    } else {
                        app.report(result.trim().lines().next().unwrap_or_default(), false, cx);
                    }
                }
            },
        );
    }

    fn command(&mut self, args: Vec<String>, label: &str, window: &Window, cx: &mut Context<Self>) {
        match args.first().map(String::as_str) {
            // A squash merge only stages; there is no commit to take back.
            Some("merge") if !args.iter().any(|arg| arg == "--squash") => self.undoable("merge"),
            Some("cherry-pick") => self.undoable("cherry-pick"),
            Some("rebase") => self.undoable("rebase"),
            _ => {}
        }
        self.mutate(label, window, cx, move |root| {
            git::git(root, &args.iter().map(String::as_str).collect::<Vec<_>>())
        });
    }

    /// Marks the change the next `mutate` makes as one that **Undo** can take back.
    fn undoable(&mut self, what: &'static str) {
        self.undo_pending = self
            .repo
            .as_ref()
            .and_then(|repo| repo.commits.first())
            .map(|head| (what, head.id.clone()));
    }

    /// The change **Undo** would take back, while the branch is still where that change left it.
    fn undo_offer(&self) -> Option<&'static str> {
        let (undo, repo) = (self.undo.as_ref()?, self.repo.as_ref()?);
        (!self.busy
            && repo.operation.is_none()
            && repo.root == undo.root
            && repo.commits.first().is_some_and(|head| head.id == undo.after))
        .then_some(undo.what)
    }

    fn undo_move(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(undo) = self.undo.clone() else {
            return;
        };
        self.ask(
            &format!("Undo the {}?", undo.what),
            "The branch goes back to where it was before. Uncommitted work is kept.",
            "Undo",
            window,
            cx,
            move |app, window, cx| {
                app.undo = None;
                app.mutate("Undoing…", window, cx, move |root| {
                    git::undo_to(root, &undo.before, &undo.after)
                })
            },
        );
    }

    /// Asks, then repeats `commits`, oldest first, on `branch` and leaves the user there.
    fn pick_onto(
        &mut self,
        branch: String,
        commits: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(root), Some(repo)) = (self.root(), &self.repo) else {
            return;
        };
        let from = repo.branch.clone();
        let what = match commits.len() {
            1 => "this commit".to_owned(),
            count => format!("{count} commits"),
        };
        self.ask(
            &format!("Cherry-pick {what} onto {branch}?"),
            &format!(
                "GitDesk switches to {branch} and repeats the changes there. Uncommitted work stays on {from} as a stash."
            ),
            "Cherry-pick",
            window,
            cx,
            move |app, window, cx| {
                let tip = format!("refs/heads/{branch}");
                app.job(
                    "Cherry-picking…",
                    window,
                    cx,
                    move || git::git(&root, &["rev-parse", "--verify", &tip]),
                    move |app, tip, window, cx| {
                        // Undo puts `branch` back where it is now.
                        app.undo_pending = Some(("cherry-pick", tip.trim().to_owned()));
                        app.mutate("Cherry-picking…", window, cx, move |root| {
                            git::cherry_pick_onto(root, &branch, &from, &commits)
                        });
                    },
                );
            },
        );
    }

    /// After a push that GitHub refused because the account may not write to the repository,
    /// offers to fork it and push to the fork.
    fn offer_fork(&mut self, error: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(session), Some(slug)) = (self.session(), self.github_slug()) else {
            return;
        };
        if !git::push_denied(error) {
            return;
        }
        self.ask(
            &format!("Fork {slug}?"),
            "Your account cannot push to this repository. GitDesk can fork it to your account on GitHub, make the fork this repository's origin, keep the original as upstream, and push your branch to the fork.",
            "Fork and push",
            window,
            cx,
            move |app, window, cx| {
                let progress = app.watch_progress(cx);
                app.mutate("Forking repository…", window, cx, move |root| {
                    let fork = github::fork(&session, &slug)?;
                    git::push_to_fork(root, &fork, &progress)
                })
            },
        );
    }

    /// Asks GitHub for the pictures of the authors in History, once for each pushed tip.
    /// Without a sign-in, or away from github.com, History shows names alone.
    fn load_avatars(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (Some(repo), Some(session), Some(slug)) = (&self.repo, self.session(), self.github_slug())
        else {
            return;
        };
        // GitHub knows only the commits that were pushed.
        let Some(tip) = repo.commits.iter().find(|commit| !repo.unpushed.contains(&commit.id))
        else {
            return;
        };
        let key = (repo.root.clone(), tip.id.clone());
        if self.avatars_for.as_ref() == Some(&key) {
            return;
        }
        self.avatars_for = Some(key.clone());
        let tip = key.1.clone();
        let work = cx
            .background_executor()
            .spawn(async move { github::avatars(&session, &slug, &tip) });
        cx.spawn_in(window, async move |view, cx| {
            let Ok((commits, pictures)) = work.await else {
                return;
            };
            let _ = view.update(cx, |app, cx| {
                if app.avatars_for.as_ref() != Some(&key) {
                    return;
                }
                // Each picture is read once and shared by its author's commits.
                let pictures: Vec<_> = pictures.into_iter().map(views::picture).collect();
                app.avatars = commits
                    .into_iter()
                    .filter_map(|(sha, at)| Some((sha, pictures.get(at)?.clone()?)))
                    .collect();
                cx.notify();
            });
        })
        .detach();
    }

    /// The repository to fetch in the background, when nothing else is using it.
    fn idle_root(&self) -> Option<PathBuf> {
        let repo = self.repo.as_ref()?;
        (!self.busy && self.form.is_none() && repo.operation.is_none() && !repo.remote.is_empty())
            .then(|| repo.root.clone())
    }

    /// Opens the folder dropped on the window, or the folder of a dropped file.
    fn open_dropped(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = paths.first() else {
            return;
        };
        let folder = if path.is_dir() { Some(path.as_path()) } else { path.parent() };
        self.open(folder.unwrap_or(path).to_owned(), window, cx);
    }

    /// Switches branch, asking first where uncommitted work should go.
    fn switch_branch(
        &mut self,
        args: Vec<String>,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = &self.repo else {
            return;
        };
        let from = repo.branch.clone();
        if repo.files.entries.is_empty() {
            return self.command(args, "Switching branch…", window, cx);
        }
        let go = |carry: git::Carry| {
            let (args, from) = (args.clone(), from.clone());
            move |app: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                app.mutate("Switching branch…", window, cx, move |root| {
                    git::switch(root, &args, &from, carry)
                })
            }
        };
        self.ask(
            &format!("Bring your changes to {target}?"),
            &format!(
                "You have uncommitted changes. Bring them along, or leave them on {from} as a stash to apply when you come back."
            ),
            "Bring them along",
            window,
            cx,
            go(git::Carry::Bring),
        );
        if let Some(confirm) = &mut self.confirm {
            confirm.other = Some((format!("Leave them on {from}"), Box::new(go(git::Carry::Leave))));
        }
    }

    /// Asks before a merge, saying first whether Git expects it to conflict.
    fn merge_branch(
        &mut self,
        branch: String,
        squash: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(root) = self.root() else {
            return;
        };
        let target = branch.clone();
        self.job(
            "Checking for conflicts…",
            window,
            cx,
            move || Ok(git::merge_conflicts(&root, &target)),
            move |app, conflicts, window, cx| {
                app.report("Ready", false, cx);
                let outlook = match conflicts.as_deref() {
                    Some([]) => "Git can combine the two branches without conflicts.".to_owned(),
                    Some(files) => {
                        let mut names = files.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
                        if files.len() > 5 {
                            names += &format!(" and {} more", files.len() - 5);
                        }
                        let (count, them) = match files.len() {
                            1 => ("1 file".to_owned(), "it"),
                            n => (format!("{n} files"), "them"),
                        };
                        format!("{count} will conflict: {names}. The merge stops for you to resolve {them}.")
                    }
                    None => "Check the selected repository and branch before continuing.".to_owned(),
                };
                let (message, detail, mode) = if squash {
                    (
                        format!("Squash {branch} into the current branch?"),
                        format!("Every change is staged for you to commit from Changes as one commit. {outlook}"),
                        "--squash",
                    )
                } else {
                    (format!("Merge {branch} into the current branch?"), outlook, "--no-edit")
                };
                let args = ["merge", mode, "--", branch.as_str()].map(String::from).to_vec();
                app.ask(&message, &detail, "Merge", window, cx, move |app, window, cx| {
                    app.command(args, "Merging…", window, cx)
                });
            },
        );
    }

    fn confirm(
        &mut self,
        message: &str,
        args: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask(
            message,
            "Check the selected repository and branch before continuing.",
            "Continue",
            window,
            cx,
            move |app, window, cx| app.command(args, "Running Git…", window, cx),
        );
    }

    /// Asks before a change that is hard to undo, then runs it if the same repository is open.
    fn ask(
        &mut self,
        message: &str,
        detail: &str,
        accept: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.confirm = Some(Confirm {
            message: message.into(),
            detail: detail.into(),
            accept: accept.into(),
            root: self.root(),
            back: window.focused(cx),
            then: Box::new(then),
            other: None,
        });
        self.confirm_focus.focus(window, cx);
        cx.notify();
    }

    /// Closes the confirmation dialog and, on a yes, runs what it was asked about.
    fn answer(&mut self, accept: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.confirm.take() else {
            return;
        };
        if let Some(back) = &confirm.back {
            back.focus(window, cx);
        }
        if accept && self.root() == confirm.root {
            (confirm.then)(self, window, cx);
        }
        cx.notify();
    }

    /// Closes the confirmation dialog on its second choice.
    fn answer_other(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(confirm) = &mut self.confirm
            && let Some((_, other)) = confirm.other.take()
        {
            confirm.then = other;
            self.answer(true, window, cx);
        }
    }

    fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.transfer(&["fetch", "--all", "--prune"], "Fetching…", window, cx);
    }

    /// Fast-forwards when possible. Diverged branches are reconciled only after confirmation.
    fn pull(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else {
            return;
        };
        let pull = |app: &mut Self, mode: &str, window: &mut Window, cx: &mut Context<Self>| {
            app.transfer(&["pull", mode, "--no-edit"], "Pulling commits…", window, cx);
        };
        if repo.ahead == 0 || repo.behind == 0 {
            return pull(self, "--ff-only", window, cx);
        }
        let message = format!("Pull {} into {}?", repo.upstream, repo.branch);
        let detail = format!(
            "Your branch and {} have each moved on. Git will combine them by merging, or by rebasing if this repository is configured to. You have {} local and {} remote commits.",
            repo.upstream, repo.ahead, repo.behind
        );
        self.ask(
            &message,
            &detail,
            "Pull",
            window,
            cx,
            move |app, window, cx| pull(app, "--ff", window, cx),
        );
    }

    fn push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(root) = self.root() else {
            return;
        };
        let upstream = self.repo.as_ref().map(|repo| repo.upstream.clone()).unwrap_or_default();
        let asked = upstream.clone();
        let tags = self.repo.as_ref().map(|repo| repo.unpushed_tags.join(", ")).unwrap_or_default();
        self.job(
            "Looking at what would leave…",
            window,
            cx,
            move || git::push_dossier(&root, &asked),
            move |app, dossier, window, cx| {
                app.report("Ready", false, cx);
                let destination = if upstream.is_empty() { "origin" } else { upstream.as_str() };
                let mut detail = if dossier.commits.is_empty() {
                    format!("No commits leave; only tags go to {destination}: {tags}.")
                } else {
                    format!(
                        "{} and {} go to {destination}.",
                        views::plural(dossier.commits.len(), "commit", "commits"),
                        views::plural(dossier.files.len(), "file", "files")
                    )
                };
                for (kind, path) in dossier.files.iter().take(8) {
                    detail.push_str(&format!("\n{kind} {path}"));
                }
                if dossier.files.len() > 8 {
                    detail.push_str(&format!("\nand {} more files", dossier.files.len() - 8));
                }
                if !dossier.commits.is_empty() {
                    detail.push_str("\n\nCommits:\n");
                    for (short, _, subject) in dossier.commits.iter().take(8) {
                        detail.push_str(&format!("{short} {subject}\n"));
                    }
                    if dossier.commits.len() > 8 {
                        detail.push_str(&format!("and {} more", dossier.commits.len() - 8));
                    }
                }
                if dossier.secrets.is_empty() {
                    detail.push_str("\nNo secrets spotted in the added lines.");
                } else {
                    detail.push_str(&format!("\n{} possible {} in the added lines:\n", dossier.secrets.len(), if dossier.secrets.len() == 1 { "secret" } else { "secrets" }));
                    for secret in dossier.secrets.iter().take(6) {
                        detail.push_str(&format!("{}:{}  {}  {}\n", secret.path, secret.line, secret.kind, secret.value));
                    }
                    if dossier.secrets.len() > 6 {
                        detail.push_str(&format!("and {} more", dossier.secrets.len() - 6));
                    }
                }
                let accept = if dossier.secrets.is_empty() { "Push" } else { "Push anyway" };
                app.ask("Push the current branch?", &detail, accept, window, cx, |app, window, cx| {
                    let progress = app.watch_progress(cx);
                    app.mutate("Pushing branch…", window, cx, move |root| {
                        git::push_current(root, false, &progress)
                    })
                });
            },
        );
    }

    fn force_push(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else {
            return;
        };
        let message = format!("Force push {}?", repo.branch);
        let detail = format!(
            "This replaces {} with your branch and removes {} commits from it that you do not have. Git refuses if the remote changed since your last fetch.",
            repo.upstream, repo.behind
        );
        self.ask(
            &message,
            &detail,
            "Force push",
            window,
            cx,
            |app, window, cx| {
                let progress = app.watch_progress(cx);
                app.mutate("Force pushing branch…", window, cx, move |root| {
                    git::push_current(root, true, &progress)
                })
            },
        );
    }

    /// Marks the chosen commit as the first bad one, ready for the last good one to be picked.
    fn bisect_start(&mut self, bad: String, window: &Window, cx: &mut Context<Self>) {
        // Git checks out other commits while it searches, and local changes stop it halfway.
        if self.repo.as_ref().is_some_and(|repo| !repo.files.entries.is_empty()) {
            self.report("Commit or stash your changes before a bisect.", true, cx);
            return;
        }
        self.bisect_bad = Some(bad.clone());
        self.command(
            vec!["bisect".into(), "start".into(), bad],
            "Starting bisect…",
            window,
            cx,
        );
    }

    /// Marks the clicked commit as the last good one, which starts the walk to the culprit.
    fn bisect_pick(&mut self, good: String, window: &Window, cx: &mut Context<Self>) {
        self.bisect_bad = None;
        self.mutate("Starting the bisect search…", window, cx, move |root| {
            bisect_step(root, &["bisect", "good", good.as_str()])
        });
    }

    /// Answers the tested commit: it either works and the walk goes on, or it broke and Git
    /// names the culprit.
    fn bisect_mark(&mut self, good: bool, window: &Window, cx: &mut Context<Self>) {
        let word = if good { "good" } else { "bad" };
        self.mutate("Testing the checked-out commit…", window, cx, move |root| {
            bisect_step(root, &["bisect", word])
        });
    }

    /// Ends the search without a culprit and puts the branch back.
    fn bisect_abort(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.bisect_bad = None;
        self.mutate("Ending the bisect…", window, cx, |root| {
            git::git(root, &["bisect", "reset"])
        });
    }

    /// Puts the backup of the last discard back into the working tree.
    fn restore_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(
            "Restore the last discarded changes?",
            "GitDesk reapplies the backup it made at the last discard. Files it kept are overwritten with what the backup holds, and the backup stays in place until the next discard.",
            "Restore",
            window,
            cx,
            move |app, window, cx| {
                app.mutate("Restoring discarded changes…", window, cx, |root| {
                    git::git(root, &["stash", "apply", "--quiet", "refs/gitdesk/undo"])
                        .map(|_| "Discarded changes are back.".to_owned())
                })
            },
        );
    }

    /// Discards a row, or the selection it belongs to. An unstaged row loses its working-tree
    /// changes; a staged row goes back to the last commit.
    fn discard_file(
        &mut self,
        file: &git::FileChange,
        staged: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = self.group(file, staged);
        let (message, detail) = match (staged, files.as_slice()) {
            (true, [file]) if file.index == 'A' => (
                format!("Delete {}?", file.path),
                "This file is new in the commit you are preparing. It will be permanently deleted.",
            ),
            (true, [file]) => (
                format!("Discard changes to {}?", file.path),
                "The file goes back to the last commit. Its staged changes, and any unstaged edits to it, will be permanently lost.",
            ),
            (true, files) => (
                format!("Discard changes to {} files?", files.len()),
                "The selected files go back to the last commit. Their staged changes, and any unstaged edits to them, will be permanently lost, and selected new files will be deleted.",
            ),
            (false, [file]) if file.index == '?' => (
                format!("Delete {}?", file.path),
                "This new file is not in Git. It will be permanently deleted.",
            ),
            (false, [file]) => (
                format!("Discard changes to {}?", file.path),
                "Unstaged edits to this file will be permanently lost. Staged changes are kept.",
            ),
            (false, files) => (
                format!("Discard changes to {} files?", files.len()),
                "Unstaged edits to the selected files will be permanently lost, and selected new files will be deleted. Staged changes are kept.",
            ),
        };
        self.ask(
            &message,
            detail,
            "Discard",
            window,
            cx,
            move |app, window, cx| {
                app.mutate("Discarding changes…", window, cx, move |root| {
                    if staged {
                        git::discard_staged(root, &files)
                    } else {
                        git::discard(root, &files)
                    }
                })
            },
        );
    }

    /// Moves the changes to a row, or the selection it belongs to, into a stash.
    fn stash_file(
        &mut self,
        file: &git::FileChange,
        staged: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let paths: Vec<String> = self.group(file, staged).into_iter().map(|file| file.path).collect();
        let (message, detail) = match paths.as_slice() {
            [_] => (
                format!("Stash the changes to {}?", file.path),
                "They leave the working tree and wait in Branches, under Stashes.",
            ),
            paths => (
                format!("Stash the changes to {} files?", paths.len()),
                "They leave the working tree and wait in Branches, under Stashes.",
            ),
        };
        self.ask(
            &message,
            detail,
            "Stash",
            window,
            cx,
            move |app, window, cx| {
                app.mutate("Stashing changes…", window, cx, move |root| {
                    git::stash_paths(root, &paths)
                })
            },
        );
    }

    fn discard_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else {
            return;
        };
        let files = &repo.files.entries;
        let untracked = files.iter().filter(|file| file.index == '?').count();
        let edited = files.iter().filter(|file| file.has_work()).count() - untracked;
        let detail = format!(
            "Unstaged edits to {edited} tracked files will be permanently lost and {untracked} new files will be permanently deleted. Staged changes are kept."
        );
        self.ask(
            "Discard all unstaged changes?",
            &detail,
            "Discard all",
            window,
            cx,
            move |app, window, cx| {
                app.mutate("Discarding changes…", window, cx, move |root| {
                    if edited > 0 {
                        git::git(root, &["restore", "--worktree", "--", "."])?;
                    }
                    if untracked > 0 {
                        git::git(root, &["clean", "-f", "-d"])?;
                    }
                    Ok(String::new())
                })
            },
        );
    }

    fn save_recent(&self) -> git::Result<()> {
        let value = self
            .recent
            .iter()
            .filter_map(|p| p.to_str())
            .filter(|p| !p.contains('\n'))
            .collect::<Vec<_>>()
            .join("\n");
        settings_write("repositories", &value)
    }

    fn remove_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.recent.retain(|recent| recent != path);
        match self.save_recent() {
            Ok(()) => self.report("Removed from the list. The folder is untouched.", false, cx),
            Err(error) => self.report(error, true, cx),
        }
    }

    fn check_updates(&mut self, announce: bool, cx: &mut Context<Self>) {
        self.update = update::Status::Checking;
        let work = cx.background_executor().spawn(async { update::check() });
        self.update_task = Some(cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |app, cx| {
                app.update = match result {
                    Ok(Some(tag)) => {
                        if announce && !app.busy {
                            app.report(
                                format!(
                                    "GitDesk {tag} is available. Get it from Settings → Updates."
                                ),
                                false,
                                cx,
                            );
                        }
                        update::Status::Available(tag)
                    }
                    Ok(None) => update::Status::Current,
                    Err(error) => update::Status::Failed(error),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn install_update(&mut self, tag: String, window: &mut Window, cx: &mut Context<Self>) {
        let message = format!("Install GitDesk {tag}?");
        self.ask(
            &message,
            "GitDesk will download the installer, verify it, and close so the update can be installed. Unsaved commit messages are lost.",
            "Install",
            window,
            cx,
            move |app, window, cx| {
                app.job(
                    "Downloading update…",
                    window,
                    cx,
                    move || update::install(&tag),
                    |_, (), _, cx| cx.quit(),
                );
            },
        );
    }

    /// Keeps the selected row when the refreshed status still has it.
    fn reselect(&mut self, snapshot: &git::Snapshot) {
        self.current_file = self.current_file.take().and_then(|(file, staged)| {
            snapshot
                .files
                .entries
                .iter()
                .find(|entry| {
                    entry.path == file.path
                        && if staged {
                            entry.has_staged()
                        } else {
                            entry.has_work()
                        }
                })
                .map(|entry| (entry.clone(), staged))
        });
    }

    /// Reloads status and the open diff without blocking the window, as when returning from
    /// an editor. The result is dropped if any job started in the meantime.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root() else {
            return;
        };
        if self.busy || self.form.is_some() || self.sync_task.is_some() {
            return;
        }
        let generation = self.generation;
        let (whitespace, whole) = (self.whitespace, self.whole_file);
        let selected = self
            .current_file
            .clone()
            .filter(|_| self.page == Page::Changes);
        let work = cx.background_executor().spawn(async move {
            let read = |file: &git::FileChange, staged: bool| {
                // A conflicted file shows its working copy, which an editor may have changed.
                if file.has_conflict() {
                    (None, Some(git::working_copy(&root, &file.path)))
                } else {
                    (git::diff(&root, file, staged, whitespace, whole).ok(), None)
                }
            };
            // The file in view is read alongside the snapshot. The reading stands when the
            // snapshot finds the file as it was, which is what the diff depends on.
            let (snapshot, early) = std::thread::scope(|scope| {
                let early = selected
                    .as_ref()
                    .map(|(file, staged)| (file, scope.spawn(move || read(file, *staged))));
                let snapshot = git::snapshot(&root);
                (snapshot, early.map(|(file, reading)| (file, reading.join())))
            });
            let snapshot = snapshot?;
            let file = selected.as_ref().and_then(|(file, staged)| {
                let file = snapshot.files.entries.iter().find(|entry| {
                    entry.path == file.path
                        && if *staged {
                            entry.has_staged()
                        } else {
                            entry.has_work()
                        }
                })?;
                Some((file, *staged))
            });
            let (diff, working) = match (file, early) {
                (Some((file, _)), Some((was, Ok(reading)))) if file == was => reading,
                (Some((file, staged)), _) => read(file, staged),
                (None, _) => (None, None),
            };
            let leaks = git::staged_secrets(&root).unwrap_or_default();
            Ok::<_, String>((snapshot, diff, working, leaks))
        });
        self.sync_task = Some(cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |app, cx| {
                app.sync_task = None;
                let (snapshot, diff, working, leaks) = match result {
                    Ok(loaded) => loaded,
                    Err(error) => {
                        if !app.busy && app.generation == generation {
                            app.report(error, true, cx);
                        }
                        return;
                    }
                };
                if app.busy
                    || app.generation != generation
                    || app.form.is_some()
                    || app.root().as_ref() != Some(&snapshot.root)
                {
                    return;
                }
                let had_selection = app.current_file.is_some();
                app.reselect(&snapshot);
                match (&app.current_file, diff) {
                    (Some((file, _)), Some(diff)) if *diff.text != *app.details.text => {
                        app.details = Details::new(file.path.clone(), diff);
                    }
                    (None, _) if had_selection => app.details = Details::default(),
                    _ => {}
                }
                if let Some(working) = working {
                    app.details.reload_working(working);
                }
                app.replace_snapshot(snapshot, cx);
                app.leaks = leaks;
                cx.notify();
            });
        }));
    }

    fn inspect<T: Into<git::Preview> + Send + 'static>(
        &mut self,
        title: String,
        window: &Window,
        cx: &mut Context<Self>,
        inspect: impl FnOnce(&Path) -> git::Result<T> + Send + 'static,
    ) {
        let Some(root) = self.root() else {
            return;
        };
        self.job(
            "Loading details…",
            window,
            cx,
            move || inspect(&root),
            move |app, text, _, cx| {
                app.details = Details::new(title, text);
                app.report("Ready", false, cx);
            },
        );
    }

    fn select_file(
        &mut self,
        file: git::FileChange,
        staged: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy {
            return;
        }
        let (whitespace, whole) = (self.whitespace, self.whole_file);
        let title = file.path.clone();
        self.current_file = Some((file.clone(), staged));
        self.details = Details::default();
        if file.has_conflict() {
            let Some(root) = self.root() else {
                return;
            };
            self.job(
                "Loading conflict…",
                window,
                cx,
                move || {
                    let text = git::diff(&root, &file, false, false, false)?;
                    let sides = git::conflict_sides(&root, &file.path)?;
                    Ok((text, sides, git::working_copy(&root, &file.path)))
                },
                move |app, (text, sides, working), _, cx| {
                    app.details = Details::new(title, text);
                    app.report(
                        match working.conflicts {
                            0 => "No conflict markers are left. Mark the file resolved when it is ready.".to_owned(),
                            1 => "1 conflict to resolve. Choose a side, or edit the file in your editor.".to_owned(),
                            n => format!("{n} conflicts to resolve. Choose a side, or edit the file in your editor."),
                        },
                        false,
                        cx,
                    );
                    app.details.conflict(sides, working);
                },
            );
        } else {
            self.inspect(title, window, cx, move |root| {
                git::diff(root, &file, staged, whitespace, whole)
            });
        }
    }

    /// Counts the conflicts in the file again, since an editor may have changed it since it
    /// was loaded, then asks before staging it as resolved.
    fn mark_resolved(&mut self, path: String, window: &Window, cx: &mut Context<Self>) {
        let Some(root) = self.root() else {
            return;
        };
        let file = path.clone();
        self.job(
            "Checking the file for conflict markers…",
            window,
            cx,
            move || Ok(git::working_copy(&root, &file)),
            move |app, working, window, cx| {
                let (message, detail) = match working.conflicts {
                    0 => (
                        format!("Mark {path} as resolved?"),
                        "Git stages the file as it is now.",
                    ),
                    left => (
                        if left == 1 {
                            format!("{path} still has 1 conflict. Mark it as resolved anyway?")
                        } else {
                            format!("{path} still has {left} conflicts. Mark it as resolved anyway?")
                        },
                        "The conflict markers would be committed as part of the file.",
                    ),
                };
                if app.details.title == path {
                    app.details.reload_working(working);
                }
                app.report("Ready", false, cx);
                let args = vec!["add".to_owned(), "--".to_owned(), path];
                app.ask(&message, detail, "Mark resolved", window, cx, move |app, w, cx| {
                    app.command(args, "Running Git…", w, cx)
                });
            },
        );
    }

    /// Shows a changed picture as `view` asks, working out the difference first if need be.
    fn show_image_view(&mut self, view: views::ImageView, cx: &mut Context<Self>) {
        self.image_view = view;
        cx.notify();
        let [Some(before), Some(after)] = self.details.images.clone() else {
            return;
        };
        if view != views::ImageView::Difference || self.details.difference.is_some() {
            return;
        }
        let work = cx
            .background_executor()
            .spawn(async move { (views::difference(&before.bytes, &after.bytes), after) });
        self.image_task = Some(cx.spawn(async move |view, cx| {
            let (difference, after) = work.await;
            let _ = view.update(cx, |app, cx| {
                // The file shown may have changed while this was worked out.
                if app.details.images[1].as_ref().is_some_and(|shown| std::sync::Arc::ptr_eq(shown, &after)) {
                    if difference.is_none() {
                        app.report("GitDesk could not compare these pictures.", true, cx);
                    }
                    app.details.difference = difference;
                }
                app.image_task = None;
                cx.notify();
            });
        }));
    }

    fn open_form(&mut self, form: Form, window: &mut Window, cx: &mut Context<Self>) {
        // A token or a key is typed as a password is: hidden.
        let secret = matches!(form, Form::Token | Form::ClaudeKey);
        self.starter = git::Starter::default();
        if matches!(form, Form::NewRepository) && !matches!(self.templates, Some(Ok(_))) && self.templates_task.is_none() {
            self.templates = None;
            let session = self.session();
            let work = cx.background_executor().spawn(async move { github::starters(session.as_ref()) });
            self.templates_task = Some(cx.spawn(async move |view, cx| {
                let templates = work.await;
                let _ = view.update(cx, |app, cx| {
                    if let Err(error) = &templates {
                        app.report(format!("Could not load GitHub's templates and licenses. {error}"), true, cx);
                    }
                    app.templates = Some(templates);
                    app.templates_task = None;
                    cx.notify();
                });
            }));
        }
        self.field.update(cx, |input, cx| {
            input.set_masked(secret, window, cx);
            input.set_value("", window, cx)
        });
        self.field2
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.clone_source = CloneSource::Url;
        self.clone_repos.clear();
        self.clone_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.form_launcher = window.focused(cx);
        self.form = Some(form);
        self.field.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn dismiss_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.form.take(), Some(Form::Token | Form::ClaudeKey)) {
            // A token that was typed but not used does not stay behind in the field.
            self.field
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        if let Some(handle) = self.form_launcher.take() {
            handle.focus(window, cx);
        }
        cx.notify();
    }

    fn change_clone_source(
        &mut self,
        source: CloneSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clone_source = source;
        self.clone_repos.clear();
        self.field
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.clone_search
            .update(cx, |input, cx| input.set_value("", window, cx));
        match source {
            CloneSource::Url => &self.field,
            CloneSource::GitHub => &self.clone_search,
            CloneSource::Enterprise => &self.clone_host,
        }
        .focus_handle(cx)
        .focus(window, cx);
        if source == CloneSource::GitHub {
            self.load_clone_repos(window, cx);
        }
        cx.notify();
    }

    fn load_clone_repos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = match self.clone_source {
            CloneSource::GitHub => "github.com".to_owned(),
            CloneSource::Enterprise => self.clone_host.read(cx).value().trim().to_owned(),
            CloneSource::Url => return,
        };
        self.clone_repos.clear();
        self.field
            .update(cx, |input, cx| input.set_value("", window, cx));
        if host.is_empty()
            || !host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-'))
            || host.starts_with('-')
        {
            self.report(
                "Enter the hostname of your GitHub Enterprise instance.",
                true,
                cx,
            );
            return;
        }
        let root = self.root().unwrap_or_else(std::env::temp_dir);
        let session = self.session();
        self.job(
            "Loading repositories…",
            window,
            cx,
            move || {
                // github.com is listed with the app's own sign-in. An Enterprise host is
                // still reached through GitHub CLI, which holds the sign-in for it.
                if host == "github.com" {
                    return github::repositories(&session.ok_or(github::SIGNED_OUT)?);
                }
                let text = git::run(
                    "gh",
                    &root,
                    &[
                        "api",
                        "--hostname",
                        &host,
                        "user/repos?per_page=100&sort=pushed",
                        "--jq",
                        " .[] | [.full_name, .clone_url] | @tsv",
                    ],
                )?;
                Ok(text
                    .lines()
                    .filter_map(|line| line.split_once('\t'))
                    .map(|(name, url)| (name.to_owned(), url.to_owned()))
                    .collect::<Vec<_>>())
            },
            |app, repos, _, cx| {
                app.clone_repos = repos;
                app.report(
                    format!(
                        "Loaded {} recently pushed repositories.",
                        app.clone_repos.len()
                    ),
                    false,
                    cx,
                );
            },
        );
    }

    fn apply_form(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(form) = self.form.clone() else {
            return;
        };
        let a = self.field.read(cx).value().trim().to_owned();
        let b = self.field2.read(cx).value().trim().to_owned();
        if a.is_empty() || (form.fields().1.is_some() && b.is_empty()) {
            self.report("Fill in all fields.", true, cx);
            return;
        }
        match form {
            Form::NewRepository => {
                let starter = self.starter.clone();
                let session = self.session();
                self.job(
                    "Creating repository…",
                    window,
                    cx,
                    move || {
                        let (session, parent) = (session.as_ref(), Path::new(&b));
                        let mut files = Vec::new();
                        if starter.readme {
                            files.push(("README.md", format!("# {a}\n")));
                        }
                        if let Some(name) = &starter.ignore {
                            files.push((".gitignore", github::gitignore(session, name)?));
                        }
                        if let Some((key, _)) = &starter.license {
                            files.push(("LICENSE", git::fill_license(&github::license(session, key)?, parent)));
                        }
                        git::new_repo(parent, &a, &files, starter.commit).and_then(|path| git::snapshot(&path))
                    },
                    Self::use_repo,
                )
            }
            Form::Clone => {
                let progress = self.watch_progress(cx);
                self.job(
                    "Cloning repository…",
                    window,
                    cx,
                    move || {
                        if !(a.starts_with("https://")
                            || a.starts_with("ssh://")
                            || a.starts_with("git@"))
                        {
                            return Err("Enter an HTTPS or SSH repository URL.".into());
                        }
                        let destination = Path::new(&b);
                        if !destination.is_absolute() || destination.exists() {
                            return Err("Choose a new absolute destination path.".into());
                        }
                        let parent = destination
                            .parent()
                            .ok_or("Destination has no parent folder.")?;
                        fs::create_dir_all(parent)
                            .map_err(|error| format!("Could not make {}. {error}", parent.display()))?;
                        let clone = ["clone", "--progress", "--", &a, &b];
                        git::transfer(parent, &clone, &progress)?;
                        git::snapshot(destination)
                    },
                    |app, repo, window, cx| {
                        // The link applies only when its repository is the one that was cloned.
                        let origin = repo.origin.as_deref().and_then(github::slug);
                        let link = app.link.take().filter(|link| {
                            origin.as_ref().is_some_and(|origin| origin.eq_ignore_ascii_case(&link.slug))
                        });
                        app.enter_repo(repo, link, window, cx)
                    },
                )
            }
            Form::NewBranch(start) => self.command(
                ["switch".into(), "-c".into(), a]
                    .into_iter()
                    .chain(start)
                    .collect(),
                "Creating branch…",
                window,
                cx,
            ),
            Form::RenameBranch(old) => self.command(
                vec!["branch".into(), "-m".into(), "--".into(), old, a],
                "Renaming branch…",
                window,
                cx,
            ),
            Form::NewTag(commit) => self.mutate("Creating tag…", window, cx, move |root| {
                git::create_tag(root, &a, &commit)
            }),
            Form::RestoreCommit(id) => {
                self.mutate("Restoring commit…", window, cx, move |root| {
                    git::restore_commit(root, &a, &id)
                })
            }
            Form::NewWorktree => self.mutate("Creating worktree…", window, cx, move |path| {
                let destination = Path::new(&a);
                if !destination.is_absolute() || destination.exists() {
                    return Err("Choose a new absolute directory for the worktree.".into());
                }
                git::git(path, &["worktree", "add", "-b", &b, "--", &a])
            }),
            Form::RenameWorktree(old) => {
                self.worktree_selection = None;
                self.mutate("Renaming worktree…", window, cx, move |path| {
                    // The worktree stays where it is; only its own folder is renamed.
                    if a.contains(['/', '\\']) || a == "." || a == ".." {
                        return Err("Enter a folder name, not a path.".into());
                    }
                    let new = Path::new(&old).with_file_name(&a);
                    if new.exists() {
                        return Err(format!("{} already exists.", new.display()));
                    }
                    git::git(path, &["worktree", "move", "--", &old, &new.to_string_lossy()])
                })
            }
            Form::Remote => self.mutate("Updating origin…", window, cx, move |path| {
                let verb = if git::git(path, &["remote", "get-url", "origin"]).is_ok() {
                    "set-url"
                } else {
                    "add"
                };
                git::git(path, &["remote", verb, "--", "origin", &a])
            }),
            Form::Identity => self.mutate("Saving Git identity…", window, cx, move |path| {
                git::git(path, &["config", "--local", "user.name", &a])?;
                git::git(path, &["config", "--local", "user.email", &b])
            }),
            Form::Token => {
                let directory = std::env::temp_dir();
                self.job(
                    "Checking the token with GitHub…",
                    window,
                    cx,
                    move || github::sign_in_with_token(&directory, &a),
                    Self::signed_in,
                );
            }
            Form::ClaudeKey => {
                let directory = std::env::temp_dir();
                self.job(
                    "Checking the key with Anthropic…",
                    window,
                    cx,
                    move || assistant::save_key(&directory, &a),
                    |app, (), window, cx| {
                        app.claude_key = true;
                        app.form = None;
                        app.field
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        app.report("The API key is saved in Git's credential helper.", false, cx);
                    },
                );
            }
        }
    }

    /// Commits, warning first when the staged lines look like credentials.
    fn commit(&mut self, amend: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_leaks(cx);
        if !self.leaks.is_empty() {
            let count = self.leaks.len();
            let mut detail = self
                .leaks
                .iter()
                .take(5)
                .map(|secret| format!("{}:{}  {}  {}", secret.path, secret.line, secret.kind, secret.value))
                .collect::<Vec<_>>()
                .join("\n");
            if count > 5 {
                detail.push_str(&format!("\nand {} more", count - 5));
            }
            detail.push_str("\n\nGitHub's own push protection may catch some, but the commit stays local until then.");
            self.ask(
                &format!("Commit {} with {count} possible {}?", if amend { "amend" } else { "these changes" }, if count == 1 { "secret" } else { "secrets" }),
                &detail,
                "Commit anyway",
                window,
                cx,
                move |app, window, cx| app.commit_now(amend, window, cx),
            );
            return;
        }
        self.commit_now(amend, window, cx);
    }

    fn commit_now(&mut self, amend: bool, window: &Window, cx: &mut Context<Self>) {
        let summary = self.message.read(cx).value();
        if summary.trim().is_empty() {
            self.report("Enter a commit summary.", true, cx);
            return;
        }
        if let Some(broken) = self.rule_breaks(cx).into_iter().next() {
            self.report(broken, true, cx);
            return;
        }
        let description = self.description.read(cx).value();
        let coauthor = self.coauthor.read(cx).value();
        let mut args = vec!["commit".to_owned()];
        if amend {
            args.push("--amend".into());
        }
        args.extend(["-m".into(), summary.trim().into()]);
        let mut body = description.trim().to_owned();
        if !coauthor.trim().is_empty() {
            let valid = coauthor.split_once('<').is_some_and(|(name, email)| {
                !name.trim().is_empty()
                    && email.ends_with('>')
                    && email.contains('@')
                    && !coauthor.contains(['\r', '\n'])
            });
            if !valid {
                self.report("Enter co-author as Name <email@example.com>.", true, cx);
                return;
            }
            if !body.is_empty() {
                body.push_str("\n\n");
            }
            body.push_str(&format!("Co-authored-by: {}", coauthor.trim()));
        }
        if !body.is_empty() {
            args.extend(["-m".into(), body]);
        }
        let Some(root) = self.root() else {
            return;
        };
        self.job(
            "Committing…",
            window,
            cx,
            move || {
                let output = git::git(&root, &args.iter().map(String::as_str).collect::<Vec<_>>())?;
                Ok((output, git::snapshot(&root)))
            },
            |app, (_output, snapshot), window, cx| {
                for input in [&app.message, &app.coauthor] {
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
                app.description.update(cx, |input, cx| input.set_value("", window, cx));
                app.show_coauthor = false;
                app.current_file = None;
                app.details = Details::default();
                match snapshot {
                    Ok(repo) => {
                        app.replace_snapshot(repo, cx);
                        app.refresh_leaks(cx);
                        app.report("Commit saved.", false, cx);
                    }
                    Err(error) => {
                        app.report(format!("Commit saved. Refresh failed. {error}"), true, cx)
                    }
                }
            },
        );
    }
}

actions!(
    gitdesk,
    [
        ShowChanges,
        ShowHistory,
        ShowXray,
        ShowRepositories,
        ShowBranches,
        ShowSettings,
        CreateBranch,
        CreatePullRequest,
        FetchRemote,
        PullCommits,
        PushCommits,
        OpenEditor,
        OpenTerminal,
        ShowInFileManager,
        ViewOnGitHub,
        Quit,
        HideApp,
        HideOthers,
        ShowAll,
        Minimize,
        Zoom,
        CloseWindow
    ]
);

/// One step of the bisect walk: Git checks out the next commit to test, or the walk ends and
/// the culprit is named. Git tells its next step on stderr, which a successful run drops, so
/// the report asks Git what it has checked out.
fn bisect_step(root: &Path, args: &[&str]) -> git::Result<String> {
    let report = git::git(root, args)?;
    if let Some(sha) = git::first_bad_commit(&report) {
        let culprit = git::git(root, &["show", "-s", "--format=%s", sha])?;
        git::git(root, &["bisect", "reset"])?;
        return Ok(format!("Found it. First bad commit: {}", culprit.trim()));
    }
    let tested = git::git(root, &["show", "-s", "--format=%s", "HEAD"])?.trim().to_owned();
    Ok(format!("Now testing {tested}"))
}

/// Runs `act` on GitDesk's window, which is the only one.
fn on_window(cx: &mut App, act: impl FnOnce(&mut Window, &mut App)) {
    if let Some(window) = cx.active_window().or_else(|| cx.windows().first().copied()) {
        let _ = window.update(cx, |_, window, cx| act(window, cx));
    }
}

/// The menu bar. macOS shows it; elsewhere the same commands live in the window.
fn menus(cx: &mut App) {
    use gpui_component::input;
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| on_window(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &Zoom, cx| on_window(cx, |window, _| window.zoom_window()));
    // Closing the window keeps GitDesk running, as a Mac app does; its Dock icon brings the
    // window back. Elsewhere, closing the window quits.
    cx.on_action(|_: &CloseWindow, cx| {
        if cfg!(target_os = "macos") {
            cx.hide();
        } else {
            on_window(cx, |window, _| window.remove_window());
        }
    });
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", HideApp, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
    ]);
    cx.set_menus(vec![
        Menu {
            name: "GitDesk".into(),
            disabled: false,
            items: vec![
                MenuItem::action("Settings…", ShowSettings),
                MenuItem::separator(),
                MenuItem::os_submenu("Services", SystemMenuType::Services),
                MenuItem::separator(),
                MenuItem::action("Hide GitDesk", HideApp),
                MenuItem::action("Hide Others", HideOthers),
                MenuItem::action("Show All", ShowAll),
                MenuItem::separator(),
                MenuItem::action("Quit GitDesk", Quit),
            ],
        },
        Menu {
            name: "Edit".into(),
            disabled: false,
            items: vec![
                MenuItem::os_action("Undo", input::Undo, OsAction::Undo),
                MenuItem::os_action("Redo", input::Redo, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action("Cut", input::Cut, OsAction::Cut),
                MenuItem::os_action("Copy", input::Copy, OsAction::Copy),
                MenuItem::os_action("Paste", input::Paste, OsAction::Paste),
                MenuItem::os_action("Select All", input::SelectAll, OsAction::SelectAll),
            ],
        },
        Menu {
            name: "View".into(),
            disabled: false,
            items: vec![
                MenuItem::action("Changes", ShowChanges),
                MenuItem::action("History", ShowHistory),
                MenuItem::action("X-Ray", ShowXray),
                MenuItem::action("Branches", ShowBranches),
                MenuItem::separator(),
                MenuItem::action("Repositories", ShowRepositories),
            ],
        },
        Menu {
            name: "Repository".into(),
            disabled: false,
            items: vec![
                MenuItem::action("Fetch", FetchRemote),
                MenuItem::action("Pull", PullCommits),
                MenuItem::action("Push", PushCommits),
                MenuItem::separator(),
                MenuItem::action("Open in Editor", OpenEditor),
                MenuItem::action("Open in Terminal", OpenTerminal),
                MenuItem::action(
                    if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in File Manager" },
                    ShowInFileManager,
                ),
                MenuItem::action("View on GitHub", ViewOnGitHub),
            ],
        },
        Menu {
            name: "Branch".into(),
            disabled: false,
            items: vec![
                MenuItem::action("New Branch…", CreateBranch),
                MenuItem::action("Create Pull Request", CreatePullRequest),
            ],
        },
        Menu {
            name: "Window".into(),
            disabled: false,
            items: vec![
                MenuItem::action("Minimize", Minimize),
                MenuItem::action("Zoom", Zoom),
                MenuItem::separator(),
                MenuItem::action("Close Window", CloseWindow),
            ],
        },
    ]);
}

/// Binds a window-wide shortcut. Text fields keep their own meaning for the same keys.
fn shortcut<A: Action>(
    cx: &mut App,
    keys: &str,
    action: A,
    window: AnyWindowHandle,
    view: &WeakEntity<GitDesk>,
    needs_repository: bool,
    run: fn(&mut GitDesk, &mut Window, &mut Context<GitDesk>),
) {
    // `load` reads "secondary" as Cmd on macOS and Ctrl elsewhere; `new` no longer does.
    let binding = KeyBinding::load(keys, Box::new(action), None, false, None, cx)
        .expect("GitDesk's own shortcuts are valid keystrokes");
    cx.bind_keys([binding]);
    let view = view.clone();
    cx.on_action(move |_: &A, cx| {
        let _ = window.update(cx, |_, window, cx| {
            let _ = view.update(cx, |app, cx| {
                if app.repo.is_some() || !needs_repository {
                    run(app, window, cx);
                }
            });
        });
    });
}

/// GitHub's rules for the open branch, with the Git settings they are checked against.
struct BranchCheck {
    found: github::BranchRules,
    /// The email Git commits with.
    email: String,
    /// Whether Git signs commits.
    signs: bool,
}

/// Puts a fix from a commit field's right-click menu in place of the misspelled word.
#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = gitdesk, no_json)]
struct FixSpelling {
    description: bool,
    start: usize,
    word: String,
    fix: String,
}

fn shortcuts(cx: &mut App, window: AnyWindowHandle, view: &WeakEntity<GitDesk>) {
    shortcut(cx, "secondary-1", ShowChanges, window, view, true, |app, w, cx| {
        app.navigate(Page::Changes, w, cx)
    });
    shortcut(cx, "secondary-2", ShowHistory, window, view, true, |app, w, cx| {
        app.navigate(Page::History, w, cx)
    });
    shortcut(cx, "secondary-3", ShowXray, window, view, true, |app, w, cx| {
        app.navigate(Page::Xray, w, cx)
    });
    shortcut(cx, "secondary-b", ShowBranches, window, view, true, |app, w, cx| {
        app.navigate(Page::Branches, w, cx)
    });
    shortcut(cx, "secondary-t", ShowRepositories, window, view, false, |app, w, cx| {
        app.navigate(Page::Repositories, w, cx)
    });
    shortcut(cx, "secondary-,", ShowSettings, window, view, false, |app, w, cx| {
        app.navigate(Page::Settings, w, cx)
    });
    shortcut(cx, "secondary-shift-n", CreateBranch, window, view, true, |app, w, cx| {
        app.open_form(Form::NewBranch(None), w, cx)
    });
    shortcut(cx, "secondary-r", CreatePullRequest, window, view, true, |app, w, cx| {
        app.create_pull_request(w, cx)
    });
    shortcut(cx, "secondary-shift-t", FetchRemote, window, view, true, GitDesk::fetch);
    shortcut(cx, "secondary-shift-p", PullCommits, window, view, true, GitDesk::pull);
    shortcut(cx, "secondary-p", PushCommits, window, view, true, GitDesk::push);
    shortcut(cx, "secondary-shift-a", OpenEditor, window, view, true, |app, w, cx| {
        if let Some(root) = app.root() {
            app.launch_editor(None, root, w, cx);
        }
    });
    shortcut(cx, "secondary-`", OpenTerminal, window, view, true, |app, w, cx| {
        app.open_terminal(w, cx)
    });
    shortcut(cx, "secondary-shift-f", ShowInFileManager, window, view, true, |app, w, cx| {
        app.reveal(None, w, cx)
    });
    shortcut(cx, "secondary-shift-g", ViewOnGitHub, window, view, true, |app, _, cx| {
        app.view_on_github("", cx)
    });
}


/// The embedded rail icons, served to gpui's svg loader by path.
struct EmbeddedAssets;

impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match path {
            "icons/folder.svg" => Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/icons/folder.svg"
            ) as &[u8]))),
            "icons/file-text.svg" => Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/icons/file-text.svg"
            ) as &[u8]))),
            "icons/clock.svg" => Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/icons/clock.svg"
            ) as &[u8]))),
            "icons/scan.svg" => Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/icons/scan.svg"
            ) as &[u8]))),
            "icons/git-branch.svg" => Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/icons/git-branch.svg"
            ) as &[u8]))),
            "icons/git-pull-request.svg" => Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/icons/git-pull-request.svg"
            ) as &[u8]))),
            "icons/settings.svg" => Ok(Some(std::borrow::Cow::Borrowed(include_bytes!(
                "../assets/icons/settings.svg"
            ) as &[u8]))),
            _ => Ok(None),
        }
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// The app's id on every system: Windows' AppUserModelID, the macOS bundle id and the Linux
/// desktop entry's name.
const APP_ID: &str = "io.github.Jarvis095.GitDesk";

fn main() {
    #[cfg(windows)]
    unsafe {
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(
            &windows::core::HSTRING::from(APP_ID),
        );
    }
    // Before any thread starts: an app opened from Finder or the Dock would otherwise not
    // find Homebrew's Git, Git LFS, Git Credential Manager or GitHub CLI.
    #[cfg(target_os = "macos")]
    unsafe {
        git::widen_path();
    }
    // A link arrives as the argument on Windows and Linux, and as an event on macOS. The
    // gitdesk command also takes a github.com address, which it opens as the link would.
    // Older macOS hands an app opened from Finder a `-psn_` process serial number.
    let argument = std::env::args_os()
        .skip(1)
        .find(|argument| !argument.to_string_lossy().starts_with("-psn_"));
    let arrival = match argument {
        None => instance::Arrival::Show,
        Some(argument) => match argument.to_str() {
            Some(text) if links::is_link(text) => instance::Arrival::Link(text.to_owned()),
            Some(text) if text.starts_with("https://github.com/") => {
                instance::Arrival::Link(format!("{}://openRepo/{text}", links::SCHEME))
            }
            // The GitDesk already running has its own working directory.
            _ => instance::Arrival::Folder(std::path::absolute(&argument).unwrap_or(argument.into())),
        },
    };
    let settings = config_dir();
    if settings.as_ref().is_some_and(|dir| instance::hand_over(dir, &arrival)) {
        return;
    }
    let (link_sender, link_receiver) = async_channel::unbounded::<instance::Arrival>();
    if let Some(dir) = &settings {
        // Without it, each launch opens a window of its own, as before.
        let _ = instance::listen(dir, link_sender.clone());
    }
    let path = match arrival {
        instance::Arrival::Folder(path) => Some(path),
        instance::Arrival::Link(link) => {
            let _ = link_sender.try_send(instance::Arrival::Link(link));
            None
        }
        instance::Arrival::Show => None,
    };
    // The repository is read while the window and its graphics start, which take about as long.
    let opening = path.map(|path| std::thread::spawn(move || git::snapshot(&path)));
    // GitDesk attaches its own screen-reader bridge, so GPUI must not attach a second one.
    let application =
        Application::new_inaccessible(gpui_platform::current_platform(false)).with_assets(EmbeddedAssets);
    let sender = link_sender.clone();
    // Clicking the Dock icon brings the window back, from the Dock too if it was minimized.
    application.on_reopen(|cx| {
        if let Some(window) = cx.windows().first().copied() {
            let _ = window.update(cx, |_, window, _| window.activate_window());
        }
    });
    application.on_open_urls(move |links| {
        for link in links {
            let _ = sender.try_send(instance::Arrival::Link(link));
        }
    });
    application.run(move |cx| {
        cx.text_system()
            .add_fonts(
                [
                    &include_bytes!("../assets/fonts/Archivo-400.ttf")[..],
                    include_bytes!("../assets/fonts/Archivo-500.ttf"),
                    include_bytes!("../assets/fonts/Archivo-600.ttf"),
                    include_bytes!("../assets/fonts/Archivo-700.ttf"),
                    include_bytes!("../assets/fonts/SplineSansMono-Regular.ttf"),
                    include_bytes!("../assets/fonts/SplineSansMono-Medium.ttf"),
                ]
                .map(std::borrow::Cow::Borrowed)
                .into(),
            )
            .expect("Could not load the bundled fonts");
        gpui_component::init(cx);
        cx.set_global(controls::KeyboardFocus::default());
        // Tab is bound as an action, so it never reaches key listeners; it is observed here.
        cx.observe_keystrokes(|event, window, cx| {
            if event.keystroke.key == "tab" && !cx.global::<controls::KeyboardFocus>().0 {
                cx.set_global(controls::KeyboardFocus(true));
                window.refresh();
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        // Read before the window opens: its minimum size depends on the text size.
        TEXT_SIZE.store(
            settings_read("text-size").trim().parse().unwrap_or(0),
            Ordering::Relaxed,
        );
        let least = min_window(cx);
        let bounds = Bounds::centered(
            None,
            size(px(1260.).max(least.width), px(830.).max(least.height)),
            cx,
        );
        // The screen-reader bridge on Windows and macOS has to attach before the window is
        // first shown, so the window opens hidden there and is shown once the bridge is in.
        let hidden = cfg!(any(windows, target_os = "macos"));
        let options = WindowOptions {
            app_id: Some(APP_ID.into()),
            show: !hidden,
            focus: !hidden,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("GitDesk".into()),
                ..Default::default()
            }),
            window_min_size: Some(least),
            ..Default::default()
        };
        cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| {
                accessibility::install(window, cx);
                let mut app = GitDesk::new(window, cx);
                if let Some(reading) = opening {
                    let read = move || {
                        reading.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                    };
                    app.job("Opening repository…", window, cx, read, GitDesk::use_repo);
                }
                app.check_updates(true, cx);
                cx.spawn_in(window, async move |view, cx| {
                    while let Ok(arrival) = link_receiver.recv().await {
                        let _ = view.update_in(cx, |app, window, cx| {
                            match arrival {
                                instance::Arrival::Link(link) => app.follow_link(&link, window, cx),
                                instance::Arrival::Folder(path) => app.open(path, window, cx),
                                instance::Arrival::Show => {}
                            }
                            window.activate_window();
                        });
                    }
                })
                .detach();
                app
            });
            shortcuts(cx, window.window_handle(), &view.downgrade());
            menus(cx);
            // The close button hides GitDesk rather than quitting it, as Cmd-W does.
            #[cfg(target_os = "macos")]
            window.on_window_should_close(cx, |_, cx| {
                cx.hide();
                false
            });
            if hidden {
                window.activate_window();
            }
            cx.new(|cx| Root::new(view, window, cx))
        })
        .expect("Could not open the GitDesk window");
        cx.activate(true);
    });
}
