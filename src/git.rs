use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

pub type Result<T> = std::result::Result<T, String>;

pub struct AccountDetails {
    pub profile: Result<(String, String)>,
    pub saved_logins: Vec<String>,
    pub author_name: String,
    pub author_email: String,
}

/// What the Accounts page shows. `profile` is the GitHub account, looked up by the caller.
pub fn account_details(root: Option<&Path>, profile: Result<(String, String)>) -> AccountDetails {
    let temp = std::env::temp_dir();
    let dir = root.unwrap_or(&temp);
    // GCM lists saved account names without retrieving credentials.
    let saved_logins = git(dir, &["credential-manager", "github", "list", "--no-ui"])
        .map(lines)
        .unwrap_or_default();
    let author = |key| {
        git(dir, &["config", "--get", key])
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    AccountDetails {
        profile,
        saved_logins,
        author_name: author("user.name"),
        author_email: author("user.email"),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub index: char,
    pub work_tree: char,
}

impl FileChange {
    pub fn has_staged(&self) -> bool {
        !matches!(self.index, ' ' | '?')
    }
    pub fn has_work(&self) -> bool {
        self.work_tree != ' '
    }
    pub fn has_conflict(&self) -> bool {
        matches!(
            (self.index, self.work_tree),
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D')
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileRow {
    pub index: usize,
    pub staged: bool,
}

/// Lines added and removed by one patch.
pub type LineCount = (u32, u32);

/// Counting lines reads every changed file, so a larger change set goes without counts.
const COUNTED_FILES: usize = 400;

#[derive(Default)]
pub struct ChangedFiles {
    pub entries: Vec<FileChange>,
    paths_lowercase: Vec<String>,
    rows: Vec<FileRow>,
    matches: Vec<FileRow>,
    query: String,
    pub staged_count: usize,
    pub conflict_count: usize,
    /// Per entry: the lines in its staged patch, then in its working-tree patch.
    lines: Vec<[Option<LineCount>; 2]>,
    /// The lines in every staged patch together. `None` when nothing was counted.
    pub staged_lines: Option<LineCount>,
}

/// What `git diff --numstat` reports per path. Binary files have no counts and are left out,
/// and so are Git LFS files: LFS would read each one in full to compare it, which takes
/// seconds for large ones, only for the lines of its pointer to be counted.
fn line_counts(root: &Path, staged: bool) -> HashMap<String, LineCount> {
    // Without `--literal-pathspecs`, which would read the exclusion as a file name.
    let mut command = git_loose(root);
    command.args(["diff", "--numstat", "-z", "--no-renames"]);
    if staged {
        command.arg("--cached");
    }
    command.args(["--", ":(exclude,attr:filter=lfs)"]);
    let Ok(output) = command.output().map_err(|e| e.to_string()).and_then(|o| result(o, "git")) else {
        return HashMap::new();
    };
    output
        .split_terminator('\0')
        .filter_map(|entry| {
            let mut fields = entry.splitn(3, '\t');
            let added = fields.next()?.parse().ok()?;
            let removed = fields.next()?.parse().ok()?;
            Some((fields.next()?.to_owned(), (added, removed)))
        })
        .collect()
}

impl ChangedFiles {
    fn count_lines(&mut self, root: &Path) {
        if self.entries.is_empty() || self.entries.len() > COUNTED_FILES {
            return;
        }
        let count = |staged: bool, any: bool| {
            if any {
                line_counts(root, staged)
            } else {
                HashMap::new()
            }
        };
        let (any_staged, any_work) = (self.staged_count > 0, self.entries.iter().any(FileChange::has_work));
        // Two Git calls, run at once.
        let (staged, work) = std::thread::scope(|scope| {
            let staged = scope.spawn(|| count(true, any_staged));
            let work = count(false, any_work);
            (joined(staged), work)
        });
        let mut total = (0, 0);
        self.lines = self
            .entries
            .iter()
            .map(|file| {
                let lines = [staged.get(&file.path).copied(), work.get(&file.path).copied()];
                if let (Some((added, removed)), false) = (lines[0], file.has_conflict()) {
                    total = (total.0 + added, total.1 + removed);
                }
                lines
            })
            .collect();
        self.staged_lines = Some(total);
    }

    /// Lines added and removed by the patch a row stands for.
    pub fn lines(&self, row: FileRow) -> Option<LineCount> {
        self.lines.get(row.index)?[usize::from(!row.staged)]
    }

    fn new(entries: Vec<FileChange>) -> Self {
        let mut rows = Vec::with_capacity(entries.len());
        let mut staged_count = 0;
        let mut conflict_count = 0;
        for (index, file) in entries.iter().enumerate() {
            if file.has_conflict() {
                conflict_count += 1;
            } else if file.has_staged() {
                rows.push(FileRow {
                    index,
                    staged: true,
                });
                staged_count += 1;
            }
            // A mixed file has a second, independently selectable working-tree patch.
            if file.has_work() {
                rows.push(FileRow {
                    index,
                    staged: false,
                });
            }
        }
        let paths_lowercase = entries.iter().map(|f| f.path.to_lowercase()).collect();
        Self {
            entries,
            paths_lowercase,
            rows,
            staged_count,
            conflict_count,
            ..Self::default()
        }
    }

    pub fn filter(&mut self, query: &str) -> bool {
        if self.query == query {
            return false;
        }
        self.query.clear();
        self.query.push_str(query);
        self.matches.clear();
        if !query.is_empty() {
            let needle = query.to_lowercase();
            self.matches.extend(
                self.rows
                    .iter()
                    .copied()
                    .filter(|row| self.paths_lowercase[row.index].contains(&needle)),
            );
        }
        true
    }

    pub fn visible(&self) -> &[FileRow] {
        if self.query.is_empty() {
            &self.rows
        } else {
            &self.matches
        }
    }
}

#[derive(Clone)]
pub struct Commit {
    pub id: String,
    pub short: String,
    pub author: String,
    pub date: String,
    pub subject: String,
    pub parents: Vec<String>,
}

#[derive(Default)]
pub struct Snapshot {
    pub root: PathBuf,
    pub branch: String,
    pub upstream: String,
    pub origin: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub files: ChangedFiles,
    pub commits: Vec<Commit>,
    pub local: Vec<String>,
    pub remote: Vec<String>,
    pub stashes: Vec<(String, String)>,
    pub worktrees: Vec<String>,
    /// Each tag with the commit it names.
    pub tags: Vec<(String, String)>,
    pub operation: Option<&'static str>,
    /// Commits on this branch that its upstream does not have yet.
    pub unpushed: HashSet<String>,
    /// Tags made in GitDesk that the next push sends.
    pub unpushed_tags: Vec<String>,
    /// Local branches last switched to, newest first, apart from the current one.
    pub recent: Vec<String>,
}

/// A change to the order of the current branch's own commits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rewrite {
    /// Folds a commit into the one before it.
    Squash,
    /// Trades places with the commit before it.
    Earlier,
    /// Trades places with the commit after it.
    Later,
}

/// The rebase that carries out a [`Rewrite`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The commit the rebase starts after. None when it starts at the very first commit.
    pub base: Option<String>,
    /// The oldest commit that changes.
    pub oldest: String,
    /// The steps, oldest first, as `git rebase --interactive` reads them.
    pub todo: String,
}

impl Snapshot {
    /// How to apply `rewrite` to the commit `sha`, or nothing when it must not be offered.
    /// The commits that change, and all after them, have to be this branch's own: not
    /// pushed, and with no merge among them.
    pub fn rewrite(&self, sha: &str, rewrite: Rewrite) -> Option<Plan> {
        let line = self.own_line();
        let at = line.iter().position(|commit| commit.id == sha)?;
        let one = [sha.to_owned()];
        match rewrite {
            Rewrite::Squash => self.squash_into(&line.get(at + 1)?.id, &one),
            Rewrite::Earlier => self.place(&one, &line.get(at + 1)?.id, false),
            Rewrite::Later => self.place(&one, &line.get(at.checked_sub(1)?)?.id, true),
        }
    }

    /// Whether `sha` is one of the branch's own commits, which GitDesk may rewrite.
    pub fn own(&self, sha: &str) -> bool {
        self.own_line().iter().any(|commit| commit.id == sha)
    }

    /// How to fold `commits` into `target`, after it in the order they have now. They need
    /// not follow one another, and every one of them has to be the branch's own.
    pub fn squash_into(&self, target: &str, commits: &[String]) -> Option<Plan> {
        let line: Vec<_> = self.own_line().into_iter().rev().collect();
        let chosen = |commit: &Commit| commits.contains(&commit.id);
        let folded: Vec<_> = line.iter().filter(|commit| chosen(commit)).map(|commit| ("squash", *commit)).collect();
        if folded.is_empty() || folded.len() != commits.len() || commits.iter().any(|id| id == target) {
            return None;
        }
        let mut order = Vec::new();
        for commit in line.iter().filter(|commit| !chosen(commit)) {
            order.push(("pick", *commit));
            if commit.id == target {
                order.extend(folded.iter().copied());
            }
        }
        arrange(&line, &order)
    }

    /// How to move `commits`, in the order they have now, to just above `target` in the list
    /// or just below it. Every one of them, and `target`, has to be the branch's own.
    pub fn place(&self, commits: &[String], target: &str, above: bool) -> Option<Plan> {
        let line: Vec<_> = self.own_line().into_iter().rev().collect();
        let at = line.iter().position(|commit| commit.id == target)?;
        let chosen = |commit: &Commit| commits.contains(&commit.id);
        let moved: Vec<_> = line.iter().filter(|commit| chosen(commit)).map(|commit| ("pick", *commit)).collect();
        if moved.is_empty() || moved.len() != commits.len() || commits.iter().any(|id| id == target) {
            return None;
        }
        // The commit they come right after, older than them: none puts them first of all.
        let after = if above {
            Some(target)
        } else {
            line[..at].iter().rev().find(|commit| !chosen(commit)).map(|commit| commit.id.as_str())
        };
        let mut order = if after.is_none() { moved.clone() } else { Vec::new() };
        for commit in line.iter().filter(|commit| !chosen(commit)) {
            order.push(("pick", *commit));
            if Some(commit.id.as_str()) == after {
                order.extend(moved.iter().copied());
            }
        }
        arrange(&line, &order)
    }

    /// The commits `from` and `to` and all between them, newest first, when each is the only
    /// parent of the one above it. History that forks or joins in between is not one change.
    pub fn run(&self, from: &str, to: &str) -> Option<Vec<String>> {
        let at = |id: &str| self.commits.iter().position(|commit| commit.id == id);
        let (a, b) = (at(from)?, at(to)?);
        let run = &self.commits[a.min(b)..=a.max(b)];
        run.windows(2)
            .all(|pair| pair[0].parents.len() == 1 && pair[0].parents[0] == pair[1].id)
            .then(|| run.iter().map(|commit| commit.id.clone()).collect())
    }

    /// The branch's own line, newest first: its commits that are not pushed, down to the
    /// first merge. Empty while an operation is under way.
    fn own_line(&self) -> Vec<&Commit> {
        let own = |commit: &&Commit| {
            self.operation.is_none()
                && commit.parents.len() < 2
                && (self.upstream.is_empty() || self.unpushed.contains(&commit.id))
        };
        let mut line = Vec::new();
        let mut next = self.commits.first();
        while let Some(commit) = next.filter(own) {
            line.push(commit);
            next = commit
                .parents
                .first()
                .and_then(|parent| self.commits.iter().find(|c| c.id == *parent));
        }
        line
    }
}

/// The rebase that puts `line`, the branch's own commits oldest first, in `order`: the same
/// commits, each with its step. It starts at the first commit whose place changes, and is
/// nothing when none does.
fn arrange(line: &[&Commit], order: &[(&str, &Commit)]) -> Option<Plan> {
    if order.len() != line.len() {
        return None;
    }
    let mut same = line
        .iter()
        .zip(order)
        .take_while(|(old, (step, new))| *step == "pick" && old.id == new.id)
        .count();
    // A squash folds into the step before it, which has to be replayed too.
    if order.get(same)?.0 == "squash" {
        same = same.checked_sub(1)?;
    }
    let oldest = line[same];
    Some(Plan {
        base: oldest.parents.first().cloned(),
        oldest: oldest.id.clone(),
        todo: order[same..].iter().map(|(step, commit)| format!("{step} {}\n", commit.id)).collect(),
    })
}

/// What a diff starts from when the first commit of all is part of it.
/// shortcut: the SHA-1 id of the empty tree, so a SHA-256 repository shows no diff for a
/// run that reaches its first commit; ask Git for the id once those repositories turn up.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Switches from `from` to `branch` and repeats `commits` there, oldest first. Uncommitted
/// work stays behind as a stash named after `from`. A commit that does not apply leaves a
/// cherry-pick to continue or abort on `branch`.
pub fn cherry_pick_onto(root: &Path, branch: &str, from: &str, commits: &[String]) -> Result<String> {
    switch(root, &["switch", "--", branch].map(String::from), from, Carry::Leave)?;
    let pick: Vec<_> = ["cherry-pick"].into_iter().chain(commits.iter().map(String::as_str)).collect();
    git(root, &pick)
}

/// Replays the branch's newest commits in the order of `plan`. The files end up as they
/// were, so uncommitted work is set aside and put back around it. If Git cannot replay a
/// commit in its new place, the branch is left as it was.
pub fn apply_rewrite(root: &Path, plan: &Plan) -> Result<String> {
    // A branch that was never pushed still shares its older commits with the one it grew from.
    let holders = git(root, &["branch", "--all", "--contains", &plan.oldest])?;
    if let Some(other) = holders.lines().find(|line| !line.starts_with('*')) {
        return Err(format!(
            "{} also has these commits. Changing them here would leave two copies of them.",
            other.trim_start_matches(['+', ' ']).trim_start_matches("remotes/")
        ));
    }
    let todo = std::env::temp_dir().join(format!("gitdesk-rebase-{}", std::process::id()));
    std::fs::write(&todo, &plan.todo).map_err(|error| error.to_string())?;
    // Git runs the "editor" in a shell and hands it the file holding its own list of steps.
    // Copying ours over that file is the whole edit.
    let copy = format!(
        "cp '{}'",
        todo.to_string_lossy().replace('\\', "/").replace('\'', "'\\''")
    );
    // Git's own autostash puts the work back unstaged, so it is set aside and put back here.
    let stashed = set_aside(root, "GitDesk: set aside to rewrite commits");
    let outcome = stashed.clone().and_then(|_| {
        git_process(root)
            .env("GIT_SEQUENCE_EDITOR", copy)
            // A squash keeps both messages, joined as Git joins them.
            .env("GIT_EDITOR", "true")
            .args(["rebase", "--interactive"])
            .arg(plan.base.as_deref().unwrap_or("--root"))
            .output()
            .map_err(|error| format!("Could not start git. {error}"))
            .and_then(|output| result(output, "git"))
    });
    let _ = std::fs::remove_file(&todo);
    let outcome = outcome.map_err(|error| {
        let _ = git(root, &["rebase", "--abort"]);
        format!(
            "Nothing was changed: Git could not replay these commits in the new order. {}",
            error.lines().next().unwrap_or_default()
        )
    });
    if stashed == Ok(true) {
        put_back(root)?;
    }
    outcome
}

/// Sets uncommitted work aside in a stash, new files included. `false` when the working
/// tree was clean, and then there is no stash of ours to pop.
fn set_aside(root: &Path, message: &str) -> Result<bool> {
    let newest = || git(root, &["rev-parse", "--quiet", "--verify", "refs/stash"]).ok();
    let before = newest();
    stash(root, Some(message))?;
    Ok(newest() != before)
}

/// Puts back what `set_aside` took, staged as it was when Git can manage that.
fn put_back(root: &Path) -> Result<()> {
    if git(root, &["stash", "pop", "--index"]).is_ok() || git(root, &["stash", "pop"]).is_ok() {
        return Ok(());
    }
    Err("Your uncommitted work could not be put back cleanly. It is kept in the newest stash, and any file Git could not merge is marked as a conflict.".into())
}

/// Where uncommitted work goes when the branch changes.
#[derive(Clone, Copy)]
pub enum Carry {
    /// Onto the branch being switched to.
    Bring,
    /// Into a stash named after the branch it was made on.
    Leave,
}

/// Runs the `git switch` in `args` with uncommitted work in the tree.
pub fn switch(root: &Path, args: &[String], from: &str, carry: Carry) -> Result<String> {
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    match carry {
        Carry::Leave => {
            let stashed = set_aside(root, &format!("Changes left on {from}"))?;
            git(root, &args).inspect_err(|_| {
                if stashed {
                    let _ = put_back(root);
                }
            })
        }
        // Git carries the work itself unless the branches differ in a file that has changes.
        // Then the work goes through a stash, which merges it into the new branch's file.
        Carry::Bring => git(root, &args).or_else(|refused| {
            if !set_aside(root, "GitDesk: carried to another branch")? {
                return Err(refused);
            }
            if let Err(error) = git(root, &args) {
                put_back(root)?;
                return Err(error);
            }
            put_back(root).map(|()| String::new())
        }),
    }
}

/// Puts the branch back on `before`, where it was until a merge, cherry-pick, rebase or
/// rewrite moved it to `after`. Uncommitted work is set aside for the move and put back.
pub fn undo_to(root: &Path, before: &str, after: &str) -> Result<String> {
    if git(root, &["rev-parse", "HEAD"])?.trim() != after {
        return Err("The branch has moved since then, so nothing was undone.".into());
    }
    let stashed = set_aside(root, "GitDesk: set aside to undo")?;
    // The tree is clean here, so nothing uncommitted is lost, and the commits that are
    // left behind stay in the reflog.
    let moved = git(root, &["reset", "--hard", before]);
    if stashed {
        put_back(root)?;
    }
    moved
}

/// The files a merge of `branch` into the current branch would leave in conflict, worked out
/// without touching the repository. `None` when Git cannot say, as before version 2.38.
pub fn merge_conflicts(root: &Path, branch: &str) -> Option<Vec<String>> {
    let output = git_process(root)
        .args(["merge-tree", "--write-tree", "--name-only", "--no-messages", "HEAD", branch])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines();
    // The tree Git wrote comes first. Without it, Git did not get as far as merging.
    lines.next()?;
    match output.status.code()? {
        0 => Some(Vec::new()),
        1 => Some(lines.map(str::to_owned).collect()),
        _ => None,
    }
}

/// A fetch nobody asked for. It may not prompt for a password or a passphrase, and its
/// failure is not reported.
pub fn fetch_quietly(root: &Path) -> bool {
    git_process(root)
        .args(["-c", "credential.interactive=false"])
        .env("GCM_INTERACTIVE", "never")
        .env_remove("GIT_ASKPASS")
        .env_remove("SSH_ASKPASS")
        .args(["fetch", "--all", "--prune", "--quiet"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// The folders a terminal on macOS searches that an app opened from Finder or the Dock does
/// not: the system's own list in /etc/paths and /etc/paths.d, and where Homebrew, MacPorts,
/// pipx, Cargo and GitHub CLI's installer put programs. Without them Git is Apple's, and its
/// helpers, such as Git LFS, Git Credential Manager and GitHub CLI, are not found at all.
#[cfg(target_os = "macos")]
fn usual_folders() -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = [
        "/opt/homebrew/bin",
        "/opt/homebrew/sbin",
        "/usr/local/bin",
        "/usr/local/sbin",
        "/opt/local/bin",
        "/opt/local/sbin",
    ]
    .into_iter()
    .map(PathBuf::from)
    .collect();
    let listed = std::iter::once(PathBuf::from("/etc/paths")).chain(
        std::fs::read_dir("/etc/paths.d")
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path()),
    );
    for file in listed {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        folders.extend(text.lines().map(str::trim).filter(|line| line.starts_with('/')).map(PathBuf::from));
    }
    if let Some(home) = std::env::home_dir() {
        folders.extend([".local/bin", ".cargo/bin", "bin"].map(|below| home.join(below)));
    }
    folders
}

/// `first`, followed by every folder of `then` that `first` lacks, keeping only folders that
/// exist and each once.
#[cfg(target_os = "macos")]
fn merged_path(first: &OsStr, then: &[PathBuf]) -> std::ffi::OsString {
    let mut folders: Vec<PathBuf> = Vec::new();
    for folder in std::env::split_paths(first).chain(then.iter().cloned()) {
        if folder.is_absolute() && !folders.contains(&folder) && folder.is_dir() {
            folders.push(folder);
        }
    }
    std::env::join_paths(folders).unwrap_or_else(|_| first.to_owned())
}

/// An app opened from Finder, the Dock or `open` starts with launchd's short `PATH`, not the
/// one the user's shell sets. A terminal sets `TERM`, and its `PATH` is left as it is.
#[cfg(target_os = "macos")]
fn opened_outside_terminal() -> bool {
    std::env::var_os("TERM").is_none()
}

/// Widens `PATH` with the usual folders that it lacks, ahead of the system's own, as a
/// terminal orders them. Then asks the user's login shell for the `PATH` it sets, in the
/// background, for the programs GitDesk starts from then on.
///
/// # Safety
/// Sets an environment variable, so it must run before any other thread starts.
#[cfg(target_os = "macos")]
pub unsafe fn widen_path() {
    if !opened_outside_terminal() {
        return;
    }
    let current = std::env::var_os("PATH").unwrap_or_default();
    let usual = usual_folders();
    let mut ahead = std::ffi::OsString::new();
    for folder in usual.iter().filter(|folder| folder.is_dir()) {
        if std::env::split_paths(&current).all(|known| &known != folder) {
            if !ahead.is_empty() {
                ahead.push(":");
            }
            ahead.push(folder);
        }
    }
    let widened = if ahead.is_empty() {
        current
    } else if current.is_empty() {
        ahead
    } else {
        ahead.push(":");
        ahead.push(&current);
        ahead
    };
    unsafe { std::env::set_var("PATH", &widened) };
    std::thread::spawn(move || {
        if let Some(shell) = login_shell_path() {
            let _ = SHELL_PATH.set(merged_path(&shell, &std::env::split_paths(&widened).collect::<Vec<_>>()));
        }
    });
}

/// `PATH` as the user's login shell sets it, once it has answered.
#[cfg(target_os = "macos")]
static SHELL_PATH: std::sync::OnceLock<std::ffi::OsString> = std::sync::OnceLock::new();

/// Runs the user's shell as a terminal would, interactive and logged in, and reads the `PATH`
/// it ends up with. A shell that takes longer than five seconds is stopped and ignored.
#[cfg(target_os = "macos")]
fn login_shell_path() -> Option<std::ffi::OsString> {
    use std::os::unix::ffi::OsStringExt;
    const MARK: &str = "__GITDESK_PATH__";
    let shell = std::env::var_os("SHELL").filter(|shell| Path::new(shell).is_absolute())?;
    let mut command = Command::new(shell);
    command
        .args(["-l", "-i", "-c", &format!("printf '{MARK}%s{MARK}' \"$PATH\"")])
        .current_dir(std::env::home_dir().unwrap_or_else(std::env::temp_dir))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().ok()?;
    let id = child.id();
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = Command::new("kill").args(["-9", "--", &format!("-{id}")]).status();
                let _ = child.wait();
                return None;
            }
        }
    }
    let bytes = reader.join().ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let path = text.split(MARK).nth(1)?.trim();
    (!path.is_empty()).then(|| std::ffi::OsString::from_vec(path.as_bytes().to_vec()))
}

pub fn process(program: &str, directory: &Path) -> Command {
    let mut command = Command::new(program);
    #[cfg(target_os = "macos")]
    if let Some(path) = SHELL_PATH.get() {
        // Programs are then looked up on this `PATH`, as well as starting with it.
        command.env("PATH", path);
    }
    command.current_dir(directory).stdin(Stdio::null());
    if program == "git" {
        // Reading status must not take the index lock from a Git command running in a terminal.
        command.env("GIT_OPTIONAL_LOCKS", "0");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

fn result(output: Output, program: &str) -> Result<String> {
    if output.status.success() {
        return String::from_utf8(output.stdout)
            .map_err(|_| format!("{program} returned text that is not valid UTF-8."));
    }
    let error = String::from_utf8_lossy(&output.stderr);
    let message = if error.trim().is_empty() {
        String::from_utf8_lossy(&output.stdout)
    } else {
        error
    };
    let message = message.trim();
    Err(if message.is_empty() {
        format!("{program} exited with {}.", output.status)
    } else {
        message.chars().take(3500).collect()
    })
}

/// Git as GitDesk runs it: paths are taken literally and it never waits for typed input.
fn git_process(directory: &Path) -> Command {
    let mut command = git_loose(directory);
    command.arg("--literal-pathspecs");
    command
}

/// Git that reads pathspecs its own way, for the commands that take none from a user.
fn git_loose(directory: &Path) -> Command {
    let mut command = process("git", directory);
    command.arg("--no-pager");
    // Git for Windows stops at 260 characters unless told otherwise, and then cannot create
    // or even see a file whose path is longer.
    if cfg!(windows) {
        command.args(["-c", "core.longpaths=true"]);
    }
    command.env("GIT_TERMINAL_PROMPT", "0");
    command
}

/// Stashes the working tree, new files included. With `--literal-pathspecs` Git saves the
/// new files and then leaves them in the tree, where they stop the stash from being applied
/// again, so this one command runs without it.
pub fn stash(root: &Path, message: Option<&str>) -> Result<String> {
    let mut command = git_loose(root);
    command.args(["stash", "push", "--include-untracked"]);
    if let Some(message) = message {
        command.args(["--message", message]);
    }
    let output = command.output().map_err(|error| format!("Could not start git. {error}"))?;
    result(output, "git")
}

/// Stashes the changes to `paths` only, new files included, and leaves the rest of the tree
/// alone.
pub fn stash_paths(root: &Path, paths: &[String]) -> Result<String> {
    let mut command = git_process(root);
    command.args(["stash", "push", "--include-untracked", "--"]);
    command.args(paths);
    let output = command.output().map_err(|error| format!("Could not start git. {error}"))?;
    result(output, "git")
}

/// The newest line Git reported while talking to a remote.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub text: String,
    pub percent: Option<u8>,
}

/// Shared between the thread running Git and the window that shows its progress.
pub type Progress = std::sync::Arc<std::sync::Mutex<Option<Transfer>>>;

pub fn latest(progress: &Progress) -> Option<Transfer> {
    progress.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn clear(progress: &Progress) {
    *progress.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Reads one report such as `Receiving objects:  45% (123/270), 1.20 MiB | 500 KiB/s`.
fn transfer_line(line: &[u8]) -> Option<Transfer> {
    let line = String::from_utf8_lossy(line);
    let text = line.split_whitespace().collect::<Vec<_>>().join(" ");
    let percent = text
        .split(' ')
        .find_map(|word| word.strip_suffix('%')?.parse().ok())
        .filter(|percent| *percent <= 100);
    (!text.is_empty()).then_some(Transfer { text, percent })
}

/// The process id of the transfer that is running, so the window can stop it. The window
/// runs one job at a time, so there is never more than one.
static TRANSFER: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);

fn running() -> std::sync::MutexGuard<'static, Option<u32>> {
    TRANSFER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stops the running transfer, if there is one. `transfer` then answers "Cancelled."
pub fn cancel() {
    let Some(id) = running().take() else {
        return;
    };
    // Git leaves the network to helper programs that keep waiting after Git itself is gone,
    // so they are ended with it: its process tree on Windows, its process group elsewhere.
    let (program, args) = if cfg!(windows) {
        ("taskkill", vec!["/T".into(), "/F".into(), "/PID".into(), id.to_string()])
    } else {
        ("kill", vec!["--".into(), format!("-{id}")])
    };
    let _ = process(program, &std::env::temp_dir()).args(args).output();
}

/// Runs a Git command that talks to a remote, publishing each progress report as it arrives.
/// `args` must include `--progress`, because Git stays quiet when no terminal is attached.
pub fn transfer(root: &Path, args: &[&str], progress: &Progress) -> Result<String> {
    let mut command = git_process(root);
    // Its own process group, which is what `cancel` ends.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start git. {error}"))?;
    *running() = Some(child.id());
    let mut stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let outcome = std::thread::scope(|scope| {
        let output = scope.spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).map(|_| bytes)
        });
        // Finished lines end with \n and are kept for the error message. A counter that is
        // still running is redrawn with \r.
        let mut messages = String::new();
        let mut line = Vec::new();
        for byte in BufReader::new(stderr).bytes() {
            let byte = byte.map_err(|error| error.to_string())?;
            if !matches!(byte, b'\r' | b'\n') {
                line.push(byte);
                continue;
            }
            if let Some(report) = transfer_line(&line) {
                if byte == b'\n' && report.percent.is_none() && !report.text.ends_with("done.") {
                    messages.push_str(&report.text);
                    messages.push('\n');
                }
                *progress.lock().unwrap_or_else(|e| e.into_inner()) = Some(report);
            }
            line.clear();
        }
        messages.push_str(&String::from_utf8_lossy(&line));
        let status = child.wait().map_err(|error| error.to_string())?;
        let stdout = output
            .join()
            .map_err(|_| "Reading Git output failed.")?
            .map_err(|error| error.to_string())?;
        result(
            Output {
                status,
                stdout,
                stderr: messages.into_bytes(),
            },
            "git",
        )
    });
    // `cancel` empties the slot before it stops Git.
    if running().take().is_none() {
        return Err("Cancelled.".into());
    }
    outcome
}

pub fn run(program: &str, directory: &Path, args: &[&str]) -> Result<String> {
    let mut command = if program == "git" {
        git_process(directory)
    } else {
        process(program, directory)
    };
    result(
        command
            .args(args)
            .output()
            .map_err(|error| format!("Could not start {program}. {error}"))?,
        program,
    )
}

pub fn git(directory: &Path, args: &[&str]) -> Result<String> {
    run("git", directory, args)
}

fn lines(output: String) -> Vec<String> {
    output
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Local branches, remote branches and tags by short name, read in one Git call. Symbolic
/// refs such as `origin/HEAD` are left out. Each tag comes with the commit it names.
#[allow(clippy::type_complexity)]
fn ref_lists(root: &Path) -> Result<(Vec<String>, Vec<String>, Vec<(String, String)>)> {
    const SPACES: [&str; 3] = ["refs/heads/", "refs/remotes/", "refs/tags/"];
    // An annotated tag is an object of its own; `*objectname` is the commit behind it.
    let format =
        "--format=%(refname)%09%(refname:short)%09%(symref)%09%(*objectname)%09%(objectname)";
    let output = git(root, &[&["for-each-ref", format][..], &SPACES].concat())?;
    let (mut local, mut remote, mut tags) = (Vec::new(), Vec::new(), Vec::new());
    for line in output.lines() {
        let mut fields = line.split('\t');
        let (Some(full), Some(name), Some("")) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let commit = fields.find(|id| !id.is_empty()).unwrap_or_default();
        match SPACES.iter().position(|space| full.starts_with(space)) {
            Some(0) => local.push(name.to_owned()),
            Some(1) => remote.push(name.to_owned()),
            Some(_) => tags.push((name.to_owned(), commit.to_owned())),
            None => {}
        }
    }
    Ok((local, remote, tags))
}

fn worktree_status(output: &str) -> Vec<FileChange> {
    output
        .split_terminator('\0')
        .filter_map(|entry| {
            let (status, path) = entry.split_at_checked(3)?;
            let mut codes = status.chars();
            Some(FileChange {
                path: path.to_owned(),
                index: codes.next()?,
                work_tree: codes.next()?,
            })
        })
        .collect()
}

/// The file each operation leaves while it is under way, and what it is called.
const OPERATIONS: [(&str, &str); 6] = [
    ("rebase-merge", "Rebase"),
    ("rebase-apply", "Rebase"),
    ("MERGE_HEAD", "Merge"),
    ("CHERRY_PICK_HEAD", "Cherry-pick"),
    ("REVERT_HEAD", "Revert"),
    ("BISECT_LOG", "Bisect"),
];

/// The top of the work tree that holds `dir`, the folder of Git's files that all its work
/// trees share, and the operation under way, from one Git call.
fn locate(dir: &Path) -> Result<(PathBuf, PathBuf, Option<&'static str>)> {
    let mut args = vec!["rev-parse", "--show-toplevel", "--git-common-dir"];
    for (marker, _) in OPERATIONS {
        args.extend(["--git-path", marker]);
    }
    let output = git(dir, &args)?;
    let mut lines = output.lines();
    let root = PathBuf::from(lines.next().unwrap_or_default());
    // Git names its own folders relative to the folder it ran in.
    let common = dir.join(lines.next().unwrap_or_default());
    let operation = lines
        .zip(OPERATIONS)
        .find_map(|(location, (_, label))| dir.join(location).exists().then_some(label));
    Ok((root, common, operation))
}

#[cfg(test)]
fn operation(root: &Path) -> Option<&'static str> {
    locate(root).ok()?.2
}

fn display_remote(remote: &str) -> String {
    let Some((_, address)) = remote.split_once("://") else {
        return remote.to_owned();
    };
    let address = address.split(['?', '#']).next().unwrap_or(address);
    let (host, path) = address.split_once('/').unwrap_or((address, ""));
    let host = host.rsplit('@').next().unwrap_or(host);
    if path.is_empty() {
        host.to_owned()
    } else {
        format!("{host}/{path}")
    }
}

pub fn snapshot(path: &Path) -> Result<Snapshot> {
    // Git cannot start in a folder that is gone, and says so in the system's words.
    if !path.is_dir() {
        let name = path.file_name().unwrap_or(path.as_os_str());
        return Err(format!(
            "The folder {} no longer exists. Remove it from the list, or open another folder.",
            name.to_string_lossy()
        ));
    }
    // A folder that holds `.git` is the top of its work tree, so the other calls need not
    // wait for Git to say where the top is. Any other folder is looked up first.
    let mut early = if path.join(".git").exists() { None } else { Some(locate(path)?) };
    loop {
        if let Some(snapshot) = read_snapshot(path, early.as_ref())? {
            return Ok(snapshot);
        }
        // The folder was not the top after all, as with `core.worktree`.
        early = Some(locate(path)?);
    }
}

/// Reads the repository in the folder `path` names, which `early` locates when it has been
/// looked up already. Without it, `path` must be the top of the work tree, and `None` says
/// it was not.
fn read_snapshot(
    path: &Path,
    early: Option<&(PathBuf, PathBuf, Option<&'static str>)>,
) -> Result<Option<Snapshot>> {
    let dir = early.map_or(path, |(root, ..)| root.as_path());
    // Starting Git is most of what each call costs, so the calls that do not wait on one
    // another's answers run at once. Their answers are read in the order the calls used to
    // run, so the same failure is reported first.
    std::thread::scope(|scope| {
        let root = dir;
        let located = early.is_none().then(|| scope.spawn(move || locate(path)));
        let run = |args: &'static [&'static str]| scope.spawn(move || git(root, args));
        let head = run(&["rev-parse", "--verify", "--quiet", "HEAD"]);
        let symbolic = run(&["symbolic-ref", "--quiet", "--short", "HEAD"]);
        let upstream = run(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]);
        // These two mean something only with an upstream, and are asked before it is known.
        let counted = run(&["rev-list", "--left-right", "--count", "HEAD...@{upstream}"]);
        let ahead = run(&["rev-list", "-n", "200", "@{upstream}..HEAD"]);
        let log = run(&[
            "log",
            "-n",
            "200",
            "-z",
            "--topo-order",
            "--format=%H%x00%h%x00%an%x00%as%x00%s%x00%P",
        ]);
        let files = scope.spawn(move || -> Result<ChangedFiles> {
            let status = git(
                root,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--untracked-files=all",
                    "--no-renames",
                ],
            )?;
            let mut files = ChangedFiles::new(worktree_status(&status));
            files.count_lines(root);
            Ok(files)
        });
        let stashes = run(&["stash", "list", "--format=%gd%x09%gs"]);
        let refs = scope.spawn(move || ref_lists(root));
        let moves = run(&["reflog", "-n", "500", "--format=%gs", "HEAD"]);
        let origin = run(&["remote", "get-url", "origin"]);
        let worktrees = run(&["worktree", "list", "--porcelain"]);

        let (top, common, operation) = match located {
            Some(located) => joined(located)?,
            None => early.cloned().expect("looked up before"),
        };
        if top != dir {
            return Ok(None);
        }
        let head = joined(head).ok();
        let branch = joined(symbolic)
            .map(|v| v.trim_end().to_owned())
            .or_else(|_| {
                git(root, &["rev-parse", "--short", "HEAD"])
                    .map(|v| format!("Detached at {}", v.trim_end()))
            })?;
        let upstream = joined(upstream)
            .map(|v| v.trim_end().to_owned())
            .unwrap_or_default();
        let counted = joined(counted);
        let mut counts = (0, 0);
        if !upstream.is_empty() {
            let output = counted?;
            let mut fields = output.split_whitespace().filter_map(|v| v.parse().ok());
            counts = (
                fields.next().unwrap_or_default(),
                fields.next().unwrap_or_default(),
            );
        }
        let log = joined(log);
        let mut commits = Vec::new();
        if head.is_some() {
            commits = log?
                .split_terminator('\0')
                .collect::<Vec<_>>()
                .chunks_exact(6)
                .map(|fields| Commit {
                    id: fields[0].to_owned(),
                    short: fields[1].to_owned(),
                    author: fields[2].to_owned(),
                    date: fields[3].to_owned(),
                    subject: fields[4].to_owned(),
                    parents: fields[5].split_whitespace().map(str::to_owned).collect(),
                })
                .collect();
        }
        let files = joined(files)?;
        let stashes = lines(joined(stashes)?)
            .into_iter()
            .filter_map(|line| {
                let (reference, subject) = line.split_once('\t')?;
                Some((reference.to_owned(), subject.to_owned()))
            })
            .collect();
        let ahead = joined(ahead);
        let unpushed = if counts.0 > 0 {
            lines(ahead?).into_iter().collect()
        } else {
            HashSet::new()
        };
        let (local, remote, tags) = joined(refs)?;
        let unpushed_tags = read_queue(&common.join(TAG_QUEUE))
            .into_iter()
            .filter(|name| tags.iter().any(|(tag, _)| tag == name))
            .collect();
        let recent = recent_branches(&joined(moves).unwrap_or_default(), &local, &branch);
        let origin = joined(origin)
            .ok()
            .map(|origin| display_remote(origin.trim_end()));
        let worktrees = lines(joined(worktrees)?)
            .into_iter()
            .filter_map(|line| line.strip_prefix("worktree ").map(str::to_owned))
            .collect();
        Ok(Some(Snapshot {
            unpushed_tags,
            recent,
            branch,
            upstream,
            origin,
            ahead: counts.0,
            behind: counts.1,
            commits,
            stashes,
            files,
            unpushed,
            local,
            remote,
            tags,
            worktrees,
            operation,
            root: top,
        }))
    })
}

/// What a thread started in a scope returned. A panic there carries on here.
fn joined<T>(handle: std::thread::ScopedJoinHandle<'_, T>) -> T {
    handle.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

/// Up to five local branches last switched to, newest first, apart from `current`, from the
/// subjects of HEAD's reflog.
fn recent_branches(moves: &str, local: &[String], current: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in moves.lines() {
        let Some((from, to)) = line
            .strip_prefix("checkout: moving from ")
            .and_then(|names| names.split_once(" to "))
        else {
            continue;
        };
        // The branch moved to is the newer of the two.
        for name in [to, from] {
            if name != current && local.iter().any(|branch| branch == name) && !found.iter().any(|seen| seen == name) {
                found.push(name.to_owned());
            }
        }
        if found.len() >= 5 {
            break;
        }
    }
    found.truncate(5);
    found
}

/// Where GitDesk notes the tags it made that are still to be pushed, beside Git's own files.
const TAG_QUEUE: &str = "gitdesk-tags-to-push";

fn tag_queue(root: &Path) -> Result<PathBuf> {
    let common = git(root, &["rev-parse", "--git-common-dir"])?;
    Ok(root.join(common.trim_end()).join(TAG_QUEUE))
}

/// The tags made in GitDesk that the next push sends.
pub fn queued_tags(root: &Path) -> Vec<String> {
    tag_queue(root).map(|file| read_queue(&file)).unwrap_or_default()
}

fn read_queue(file: &Path) -> Vec<String> {
    std::fs::read_to_string(file)
        .map(|text| text.lines().filter(|name| !name.is_empty()).map(str::to_owned).collect())
        .unwrap_or_default()
}

fn set_queued_tags(root: &Path, names: &[String]) -> Result<()> {
    let path = tag_queue(root)?;
    let written = if names.is_empty() {
        std::fs::remove_file(&path).or_else(|error| match error.kind() {
            std::io::ErrorKind::NotFound => Ok(()),
            _ => Err(error),
        })
    } else {
        std::fs::write(&path, names.join("\n") + "\n")
    };
    written.map_err(|error| format!("Could not note the tags to push. {error}"))
}

/// Makes a tag at `commit`, to be pushed with the next push, as GitHub Desktop does.
pub fn create_tag(root: &Path, name: &str, commit: &str) -> Result<String> {
    git(root, &["tag", "--", name, commit])?;
    let mut queued = queued_tags(root);
    if !queued.iter().any(|queued| queued == name) {
        queued.push(name.to_owned());
    }
    set_queued_tags(root, &queued)?;
    Ok(String::new())
}

/// Deletes a tag here, and from the tags still to be pushed.
pub fn delete_tag(root: &Path, name: &str) -> Result<String> {
    git(root, &["tag", "--delete", "--", name])?;
    let queued: Vec<String> = queued_tags(root).into_iter().filter(|queued| queued != name).collect();
    set_queued_tags(root, &queued)?;
    Ok(String::new())
}

/// What a pull request from the current branch would bring into origin's default branch:
/// that branch, how many commits, and their changes together.
pub fn pull_request_preview(root: &Path) -> Result<(String, usize, Preview)> {
    let base = git(root, &["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"])
        .ok()
        .map(|base| base.trim().to_owned())
        .or_else(|| {
            ["origin/main", "origin/master"]
                .into_iter()
                .find(|base| git(root, &["rev-parse", "--verify", "--quiet", base]).is_ok())
                .map(str::to_owned)
        })
        .ok_or("GitDesk cannot tell which branch a pull request would go into. Fetch from origin, then try again.")?;
    let commits = git(root, &["rev-list", "--count", &format!("{base}..HEAD")])?
        .trim()
        .parse()
        .unwrap_or(0);
    // Three dots: the changes since the branches parted, as GitHub shows them.
    let preview = preview(root, &["diff", "--no-color", &format!("{base}...HEAD"), "--"])?;
    Ok((base, commits, preview))
}

pub const PREVIEW_LINES: usize = 2500;
const PREVIEW_BYTES: usize = 1024 * 1024;
#[derive(Default)]
pub struct Preview {
    pub text: String,
    pub truncated: bool,
    /// The file before and after the change, when it is a picture GitDesk can draw.
    pub images: Option<[Option<Vec<u8>>; 2]>,
    /// What each hunk starts inside of on its old and new side: a comment or string that
    /// began above it in the file. In the order the hunks appear.
    pub starts: Vec<[crate::syntax::Open; 2]>,
}

impl From<String> for Preview {
    fn from(text: String) -> Self {
        Self {
            text,
            ..Self::default()
        }
    }
}

/// A picture larger than this is not loaded to be shown.
const IMAGE_BYTES: usize = 16 * 1024 * 1024;

/// Whether a path names a picture GitDesk can draw.
pub fn is_image(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| {
            ["png", "jpg", "jpeg", "gif", "webp", "bmp"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Both sides of a changed picture. Each side names a commit, or the index when empty; no
/// `after` means the file in the working tree. A side is missing when the file is not there,
/// as before it was added or after it was deleted.
pub fn image_sides(
    root: &Path,
    path: &str,
    before: &str,
    after: Option<&str>,
) -> Option<[Option<Vec<u8>>; 2]> {
    if !is_image(path) {
        return None;
    }
    let stored = |commit: &str| {
        // `--filters` gives the picture itself where Git LFS keeps only a pointer.
        let output = git_process(root)
            .args(["cat-file", "--filters", &format!("{commit}:{path}")])
            .output()
            .ok()?;
        (output.status.success() && output.stdout.len() <= IMAGE_BYTES).then_some(output.stdout)
    };
    Some([
        stored(before),
        match after {
            Some(commit) => stored(commit),
            None => std::fs::read(root.join(path))
                .ok()
                .filter(|bytes| bytes.len() <= IMAGE_BYTES),
        },
    ])
}

fn read_preview(reader: impl Read) -> io::Result<(Vec<u8>, bool)> {
    let mut reader = BufReader::new(reader);
    let mut out = Vec::new();
    let mut lines = 0;
    while lines < PREVIEW_LINES && out.len() < PREVIEW_BYTES {
        let remaining = PREVIEW_BYTES - out.len();
        let read = (&mut reader)
            .take(remaining as u64)
            .read_until(b'\n', &mut out)?;
        if read == 0 {
            return Ok((out, false));
        }
        lines += 1;
    }
    let truncated = !reader.fill_buf()?.is_empty();
    if truncated && !out.ends_with(b"\n") {
        out.truncate(
            out.iter()
                .rposition(|&byte| byte == b'\n')
                .map_or(0, |i| i + 1),
        );
    }
    Ok((out, truncated))
}

pub fn preview(root: &Path, args: &[&str]) -> Result<Preview> {
    let mut child = git_process(root)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut stderr = child.stderr.take().expect("piped stderr");
    std::thread::scope(|scope| {
        let errors = scope.spawn(move || -> io::Result<Vec<u8>> {
            let mut bytes = Vec::new();
            (&mut stderr).take(8192).read_to_end(&mut bytes)?;
            io::copy(&mut stderr, &mut io::sink())?;
            Ok(bytes)
        });
        let output = read_preview(child.stdout.take().expect("piped stdout"));
        if !matches!(output, Ok((_, false))) {
            let _ = child.kill();
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        let errors = errors
            .join()
            .map_err(|_| "Reading Git diagnostics failed.")?
            .map_err(|e| e.to_string())?;
        let (bytes, truncated) = output.map_err(|e| e.to_string())?;
        if !truncated
            && !status.success()
            && !(args.contains(&"--no-index") && status.code() == Some(1))
        {
            return Err(format!(
                "Git exited with {status}. {}",
                String::from_utf8_lossy(&errors).trim()
            ));
        }
        let text =
            String::from_utf8(bytes).map_err(|_| "This file cannot be previewed as UTF-8 text.")?;
        Ok(Preview {
            starts: hunk_starts(root, &text),
            text,
            truncated,
            images: None,
        })
    })
}

/// The first old and new line numbers of a hunk header such as `@@ -3,4 +3,5 @@`.
pub fn hunk_numbers(header: &str) -> (u32, u32) {
    let mut parts = header.split_whitespace().skip(1).take(2).map(|part| {
        part.trim_start_matches(['-', '+'])
            .split(',')
            .next()
            .and_then(|value| value.parse().ok())
            .unwrap_or(0)
    });
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// What each hunk of the diff `text` starts inside of, on its old and new side: a comment or
/// string opened above it, which only the lines of the file before the hunk can show.
fn hunk_starts(root: &Path, text: &str) -> Vec<[crate::syntax::Open; 2]> {
    use crate::syntax::{self, Open};
    struct File {
        language: Option<&'static syntax::Language>,
        /// The objects of the old and new file.
        ids: [String; 2],
        /// Where the new file is in the working tree.
        path: Option<String>,
        /// Each hunk's place among all of them, and its first old and new line.
        hunks: Vec<(usize, [u32; 2])>,
    }
    let mut files: Vec<File> = Vec::new();
    let mut count = 0;
    for line in text.lines() {
        if line.starts_with("diff --git ") {
            files.push(File {
                language: syntax::language(line.trim_end().trim_end_matches('"')),
                ids: Default::default(),
                path: None,
                hunks: Vec::new(),
            });
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        if line.starts_with("@@ ") {
            let (old, new) = hunk_numbers(line);
            file.hunks.push((count, [old, new]));
            count += 1;
        } else if !file.hunks.is_empty() {
            // A line inside a hunk is not a header, whatever it begins with.
        } else if let Some((old, new)) = line
            .strip_prefix("index ")
            .and_then(|ids| ids.split(' ').next()?.split_once(".."))
        {
            file.ids = [old.to_owned(), new.to_owned()];
        } else if let Some(path) = line.strip_prefix("+++ b/") {
            file.path = Some(path.to_owned());
        }
    }
    let mut starts = vec![[Open::Code; 2]; count];
    let wanted: Vec<(&File, &syntax::Language)> = files
        .iter()
        .filter_map(|file| Some((file, file.language.filter(|language| language.spans_lines())?)))
        .filter(|(file, _)| file.hunks.iter().any(|(_, first)| first.iter().any(|line| *line > 1)))
        .collect();
    if wanted.is_empty() {
        return starts;
    }
    let ids: Vec<&str> = wanted.iter().flat_map(|(file, _)| file.ids.iter().map(String::as_str)).collect();
    let mut contents = blobs(root, &ids).into_iter();
    for (file, language) in wanted {
        for side in 0..2 {
            let mut content = contents.next().flatten();
            // A change in the working tree is not in Git's store until it is staged.
            if content.is_none()
                && side == 1
                && let Some(path) = &file.path
            {
                content = std::fs::read(root.join(path)).ok();
            }
            let Some(content) = content else {
                continue;
            };
            let content = String::from_utf8_lossy(&content);
            let (mut lines, mut read, mut open) = (content.lines(), 1, Open::Code);
            for (place, first) in &file.hunks {
                while read < first[side] {
                    let Some(line) = lines.next() else {
                        break;
                    };
                    syntax::tokens(line, language, &mut open);
                    read += 1;
                }
                starts[*place][side] = open;
            }
        }
    }
    starts
}

/// The contents of the objects `ids` in Git's store, in order. One Git does not have is None.
fn blobs(root: &Path, ids: &[&str]) -> Vec<Option<Vec<u8>>> {
    let none = || vec![None; ids.len()];
    let child = git_process(root)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return none();
    };
    // An id Git cannot read is answered as missing, as long as there is one to read.
    let input: String = ids
        .iter()
        .map(|id| format!("{}\n", if id.is_empty() { "0000000" } else { id }))
        .collect();
    let stdin = child.stdin.take();
    // Written while the answer is read, so that a long answer cannot hold up the question.
    let writer = std::thread::spawn(move || {
        if let Some(mut stdin) = stdin {
            let _ = stdin.write_all(input.as_bytes());
        }
    });
    let output = child.wait_with_output();
    let _ = writer.join();
    let Ok(output) = output else {
        return none();
    };
    let mut rest = &output.stdout[..];
    let mut found = Vec::new();
    for _ in ids {
        // Each answer is "<id> blob <size>", the bytes and a line break, or "<id> missing".
        let Some(end) = rest.iter().position(|byte| *byte == b'\n') else {
            found.push(None);
            continue;
        };
        let header = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 1..];
        let mut parts = header.split(' ').skip(1);
        let size = match (parts.next(), parts.next()) {
            (Some("blob"), Some(size)) => size.parse::<usize>().ok(),
            _ => None,
        };
        match size.filter(|size| *size < rest.len()) {
            Some(size) => {
                found.push(Some(rest[..size].to_vec()));
                rest = &rest[size + 1..];
            }
            None => found.push(None),
        }
    }
    found
}

/// A changed submodule is shown as the commits it gained and lost, and whether it has work
/// of its own that is not committed, in place of two commit ids.
pub const SUBMODULE_LOG: &str = "--submodule=log";

/// Asks Git for every line of the file around its changes.
/// shortcut: a number larger than any file, since Git has no word for "all of it".
pub const WHOLE_FILE: &str = "--unified=1000000";

pub fn diff(
    root: &Path,
    file: &FileChange,
    staged: bool,
    whitespace: bool,
    whole: bool,
) -> Result<Preview> {
    // Hunks and lines are staged by applying this text, which needs the usual a/ and b/
    // before each path whatever `diff.noprefix` and its relatives say.
    let mut args = vec![
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        SUBMODULE_LOG,
        "--src-prefix=a/",
        "--dst-prefix=b/",
    ];
    if whitespace {
        args.push("--ignore-all-space");
    }
    if whole {
        args.push(WHOLE_FILE);
    }
    if file.index == '?' {
        args.extend([
            "--no-index",
            "--",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            &file.path,
        ]);
    } else {
        if staged {
            args.push("--cached");
        }
        args.extend(["--", &file.path]);
    }
    let mut preview = preview(root, &args)?;
    preview.images = if staged {
        image_sides(root, &file.path, "HEAD", Some(""))
    } else {
        image_sides(root, &file.path, "", None)
    };
    Ok(preview)
}

pub fn stage_patch(root: &Path, patch: &str) -> Result<String> {
    apply_patch(root, patch, "--cached")
}

/// Removes a working-tree patch from the files on disk.
pub fn discard_patch(root: &Path, patch: &str) -> Result<String> {
    apply_patch(root, patch, "--reverse")
}

/// Runs a command that reads `input` on its standard input.
pub fn feed(mut command: Command, program: &str, input: &str) -> Result<String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("Could not start {program}. {error}"))?;
    let write = child
        .stdin
        .take()
        .ok_or_else(|| format!("{program} did not accept input."))?
        .write_all(input.as_bytes());
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let response = result(output, program)?;
    write.map_err(|e| e.to_string())?;
    Ok(response)
}

fn apply_patch(root: &Path, patch: &str, mode: &str) -> Result<String> {
    let mut command = git_process(root);
    command.args(["apply", mode, "--whitespace=nowarn", "-"]);
    feed(command, "git", patch)
}

/// Runs one Git command over many paths, a batch at a time so a large selection stays under
/// the operating system's command-line length limit.
fn for_paths<'a>(
    root: &Path,
    command: &[&str],
    paths: impl IntoIterator<Item = &'a str>,
) -> Result<String> {
    let paths: Vec<&str> = paths.into_iter().collect();
    for batch in paths.chunks(100) {
        git(root, &[command, &["--"], batch].concat())?;
    }
    Ok(String::new())
}

pub fn stage(root: &Path, paths: &[String]) -> Result<String> {
    for_paths(root, &["add"], paths.iter().map(String::as_str))
}

pub fn unstage(root: &Path, paths: &[String]) -> Result<String> {
    let command: &[&str] = if git(root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_ok() {
        &["restore", "--staged"]
    } else {
        &["rm", "--cached", "-r", "-f"]
    };
    for_paths(root, command, paths.iter().map(String::as_str))
}

/// Throws away the working-tree side of each file. Staged content is kept.
/// Copies the working tree and the index into a hidden ref before throwing changes away, so
/// GitDesk can put them back. shortcut: `git stash create` cannot include untracked files, so
/// a discard of untracked files stays without a backup; upgrade when that has to survive too.
/// A clean worktree answers with nothing, and then there is nothing to protect.
pub fn backup(root: &Path) -> Result<Option<String>> {
    // A file rewritten back to its committed content leaves a stale index entry, and
    // `git stash create` then exits 1 with nothing to say, which would block the discard.
    git(root, &["update-index", "-q", "--refresh"])?;
    let created = git(root, &["stash", "create"])?.trim().to_owned();
    if created.is_empty() {
        return Ok(None);
    }
    git(root, &["update-ref", "refs/gitdesk/undo", &created])?;
    Ok(Some(created))
}

pub fn discard(root: &Path, files: &[FileChange]) -> Result<String> {
    let paths = |untracked: bool| {
        files
            .iter()
            .filter(move |file| (file.index == '?') == untracked)
            .map(|file| file.path.as_str())
    };
    backup(root)?;
    for_paths(root, &["clean", "-f"], paths(true))?;
    for_paths(root, &["restore", "--worktree"], paths(false))
}

/// Puts each file back as the last commit has it, throwing away its staged changes and any
/// unstaged edits with them. A file the commit would add has nothing to go back to, so it
/// is deleted.
pub fn discard_staged(root: &Path, files: &[FileChange]) -> Result<String> {
    let paths = |added: bool| {
        files
            .iter()
            .filter(move |file| (file.index == 'A') == added)
            .map(|file| file.path.as_str())
    };
    backup(root)?;
    for_paths(root, &["rm", "--quiet", "-f"], paths(true))?;
    for_paths(root, &["restore", "--staged", "--worktree"], paths(false))
}

/// The `.gitignore` line that matches exactly this repository-relative path.
pub fn ignore_pattern(path: &str) -> String {
    let mut pattern = String::from("/");
    for character in path.chars() {
        if matches!(character, '\\' | '*' | '?' | '[' | ']') {
            pattern.push('\\');
        }
        pattern.push(character);
    }
    if pattern.ends_with(' ') {
        pattern.insert(pattern.len() - 1, '\\');
    }
    pattern
}

pub fn ignore(root: &Path, pattern: &str) -> Result<String> {
    let file = root.join(".gitignore");
    let mut rules = match std::fs::read_to_string(&file) {
        Ok(rules) => rules,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("Could not read .gitignore. {error}")),
    };
    if !rules.is_empty() && !rules.ends_with('\n') {
        rules.push('\n');
    }
    rules.push_str(pattern);
    rules.push('\n');
    std::fs::write(&file, rules).map_err(|error| format!("Could not update .gitignore. {error}"))?;
    Ok(format!("Added {pattern} to .gitignore."))
}

/// Names who last changed every line of one file, one blame row per line. With `skip`, the
/// commits listed in `.git-blame-ignore-revs` are stepped over.
pub fn blame(root: &Path, path: &str, skip: bool) -> Result<String> {
    let mut args = vec!["blame", "--porcelain"];
    if skip {
        args.extend(["--ignore-revs-file", BLAME_IGNORE]);
    }
    args.extend(["--", path]);
    Ok(format_blame(&git(root, &args)?))
}

/// The file that lists commits blame should step over: formatting runs and the like.
pub const BLAME_IGNORE: &str = ".git-blame-ignore-revs";

/// Appends a commit to `.git-blame-ignore-revs`, once.
pub fn ignore_revision(root: &Path, id: &str) -> Result<String> {
    let file = root.join(BLAME_IGNORE);
    let mut listed = match std::fs::read_to_string(&file) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("Could not read {BLAME_IGNORE}. {error}")),
    };
    let short = id.chars().take(7).collect::<String>();
    if listed.lines().any(|line| line.trim() == id) {
        return Ok(format!("{short} is already in {BLAME_IGNORE}."));
    }
    if !listed.is_empty() && !listed.ends_with('\n') {
        listed.push('\n');
    }
    listed.push_str(id);
    listed.push('\n');
    std::fs::write(&file, listed)
        .map_err(|error| format!("Could not update {BLAME_IGNORE}. {error}"))?;
    Ok(format!(
        "Added {short} to {BLAME_IGNORE}. Commit that file to share it."
    ))
}

/// Ids of the commits that changed the number of times `needle` occurs, newest first.
pub fn pickaxe(root: &Path, needle: &str) -> Result<Vec<String>> {
    let search = format!("-S{needle}");
    Ok(lines(git(
        root,
        &["log", "-n", "200", "-i", &search, "--format=%H", "--"],
    )?))
}

/// The report of a finished bisect, naming the commit that introduced the trouble. Newer Git
/// puts the marked side in quotes; older spellings without them stay covered too.
pub fn first_bad_commit(output: &str) -> Option<&str> {
    const SUFFIXES: [&str; 3] = [
        " is the first bad commit",
        " is the first 'bad' commit",
        " is the first \"bad\" commit",
    ];
    output.lines().find_map(|line| {
        SUFFIXES
            .iter()
            .find_map(|suffix| line.strip_suffix(suffix))
            .map(str::trim_start)
    })
}

/// Fits text into a column: cut longer text, pad shorter to it.
fn fit(text: &str, width: usize) -> String {
    let mut fitted: String = text.chars().take(width).collect();
    let pad = width - fitted.chars().count();
    fitted.push_str(&" ".repeat(pad));
    fitted
}

/// Days since the Unix epoch to a UTC date, without a calendar dependency.
fn blame_date(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    // The civil-date algorithm of Howard Hinnant: the year 0 starts on March 1st, so February
    // sits inside the leap rule of the era, and an era is 400 years.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = era as i64 * 400 + yoe as i64 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Turns `git blame --porcelain` output into readable rows: the date, then the commit, then
/// its author, then the line. The columns stay narrow so the line itself keeps the room.
/// Git names the author and time once for each commit, so a later block of the same commit
/// takes them from the first.
fn format_blame(output: &str) -> String {
    use std::collections::HashMap;
    let mut rows = Vec::new();
    let mut sha = String::new();
    let mut commits: HashMap<String, (&str, i64)> = HashMap::new();
    for line in output.lines() {
        if let Some(content) = line.strip_prefix('\t') {
            let (author, epoch) = commits.get(&sha).copied().unwrap_or_default();
            rows.push(format!(
                "{} {} {} {}",
                blame_date(epoch),
                fit(&sha[..7.min(sha.len())], 7),
                // Wide enough for Git's own "Not Committed Yet".
                fit(author, 17),
                content,
            ));
        } else {
            // A block header for a new commit: the raw line number makes the columns.
            if line.split(' ').next().map(str::len) == Some(40) {
                sha = line[..40].to_owned();
            }
            if let Some(name) = line.strip_prefix("author ") {
                commits.entry(sha.clone()).or_default().0 = name;
            }
            if let Some(seconds) = line.strip_prefix("author-time ") {
                commits.entry(sha.clone()).or_default().1 = seconds.parse().unwrap_or_default();
            }
        }
    }
    if rows.is_empty() {
        // An empty file blames to nothing, and a truncated blame still names every line it has.
        String::new()
    } else {
        let mut out = rows.join("\n");
        out.push('\n');
        out
    }
}

/// The files a new repository starts with.
#[derive(Clone, Default)]
pub struct Starter {
    pub readme: bool,
    /// The name of GitHub's `.gitignore` template to write.
    pub ignore: Option<String>,
    /// The key and name of GitHub's license to write.
    pub license: Option<(String, String)>,
    /// Whether the files are committed, rather than left for the user to read and commit.
    pub commit: bool,
}

/// Creates the repository `name` in `parent` with `files`, each a name and its text. They are
/// committed as the first commit when `commit` is set.
pub fn new_repo(parent: &Path, name: &str, files: &[(&str, String)], commit: bool) -> Result<PathBuf> {
    let path = new_path(parent, name)?;
    git(
        parent,
        &[
            "init",
            "--initial-branch=main",
            "--",
            path.to_str().ok_or("Unsupported directory name.")?,
        ],
    )?;
    for (file, text) in files {
        std::fs::write(path.join(file), text).map_err(|error| format!("Could not write {file}. {error}"))?;
    }
    if commit && !files.is_empty() {
        let names: Vec<_> = files.iter().map(|(file, _)| *file).collect();
        git(&path, &[&["add", "--"][..], &names].concat())
            .and_then(|_| git(&path, &["commit", "--quiet", "-m", "Initial commit"]))
            .map_err(|error| {
                format!(
                    "{} was made, but Git could not commit its files. {}",
                    path.display(),
                    error.lines().next().unwrap_or_default()
                )
            })?;
    }
    Ok(path)
}

/// `text`, a license from GitHub, with its year and holder filled in. Without a Git user name
/// in `directory`, the holder stays a blank to fill in.
pub fn fill_license(text: &str, directory: &Path) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let year = year_of(now.map_or(0, |since| since.as_secs())).to_string();
    let holder = git(directory, &["config", "user.name"]).unwrap_or_default();
    let holder = Some(holder.trim()).filter(|name| !name.is_empty()).unwrap_or("[fullname]");
    text.replace("[year]", &year).replace("[fullname]", holder)
}

/// The year, in UTC, of a moment given in seconds since 1970.
fn year_of(seconds: u64) -> u64 {
    // Howard Hinnant's days-to-date, cut down to the year. Its years begin in March.
    let days = seconds / 86_400 + 719_468;
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    days / 146_097 * 400 + year_of_era + u64::from(day_of_year >= 306)
}

pub fn new_path(parent: &Path, name: &str) -> Result<PathBuf> {
    let valid = matches!(Path::new(name).components().collect::<Vec<_>>().as_slice(),
        [std::path::Component::Normal(component)] if component == &OsStr::new(name));
    if !valid {
        return Err("Enter a single folder name.".to_owned());
    }
    let path = parent.join(name);
    if path.exists() {
        return Err(format!("{} already exists.", path.display()));
    }
    Ok(path)
}

/// Checks out the branch of a pull request on `origin`. A branch of this repository is
/// switched to as itself, so pushing updates the pull request. A branch from a fork becomes
/// the local branch `pr/<number>`.
pub fn checkout_pull_request(
    root: &Path,
    number: &str,
    head: &str,
    same_repository: bool,
) -> Result<String> {
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return Err("That is not a pull request number.".into());
    }
    if same_repository {
        git(root, &["fetch", "origin", "--", head])?;
        return git(root, &["switch", "--", head])
            .or_else(|_| git(root, &["switch", "--track", &format!("origin/{head}")]));
    }
    let branch = format!("pr/{number}");
    git(root, &["fetch", "origin", &format!("pull/{number}/head")])?;
    if git(root, &["switch", "-c", &branch, "FETCH_HEAD"]).is_ok() {
        return Ok(String::new());
    }
    // The branch is there from an earlier checkout: move to it and take the new commits.
    git(root, &["switch", "--", &branch])?;
    git(root, &["merge", "--ff-only", "FETCH_HEAD"])
}

/// Points `origin` at a newly created repository and pushes the current branch to it.
pub fn publish(root: &Path, url: &str) -> Result<String> {
    git(root, &["remote", "add", "origin", "--", url])?;
    git(root, &["push", "--set-upstream", "origin", "HEAD"])
}

/// Splits a remote-tracking name such as `origin/feature/x` into its remote and branch.
pub fn remote_branch(root: &Path, branch: &str) -> Result<(String, String)> {
    let remotes = git(root, &["remote"])?;
    // Remote names may contain slashes, so the longest configured prefix owns the branch.
    remotes
        .lines()
        .filter_map(|remote| Some((remote, branch.strip_prefix(remote)?.strip_prefix('/')?)))
        .max_by_key(|(remote, _)| remote.len())
        .map(|(remote, name)| (remote.to_owned(), name.to_owned()))
        .ok_or_else(|| "This branch does not belong to a configured remote.".to_owned())
}

pub fn delete_remote_branch(root: &Path, branch: &str) -> Result<String> {
    let (remote, name) = remote_branch(root, branch)?;
    let reference = format!("refs/heads/{name}");
    git(root, &["push", "--delete", "--", &remote, &reference])
}

/// Whether a push was refused because the account may not write to the repository.
pub fn push_denied(error: &str) -> bool {
    error.contains("Permission to ") && error.contains(" denied to ")
}

/// Makes `fork` the repository's origin, keeps the old origin as `upstream`, and pushes the
/// current branch to the fork.
pub fn push_to_fork(root: &Path, fork: &str, progress: &Progress) -> Result<String> {
    let branch = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map_err(|_| "Check out a branch before pushing.".to_owned())?;
    // The original stays reachable as `upstream`, unless a remote already has that name.
    if git(root, &["remote", "get-url", "upstream"]).is_ok() {
        git(root, &["remote", "set-url", "origin", fork])?;
    } else {
        git(root, &["remote", "rename", "origin", "upstream"])?;
        git(root, &["remote", "add", "origin", fork])?;
    }
    let refspec = format!("HEAD:refs/heads/{}", branch.trim_end());
    let push = [
        "-c",
        "push.followTags=false",
        "push",
        "--progress",
        "--set-upstream",
        "--",
        "origin",
        &refspec,
    ];
    // GitHub answers before a new fork can take a push, so the first tries may not find it.
    let mut tries = 0;
    loop {
        match transfer(root, &push, progress) {
            Err(error) if tries < 5 && error.contains("not found") => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            outcome => return outcome,
        }
    }
}

/// Runs the push `args`, sending the tags made in GitDesk along with the branch. Other local
/// tags stay behind. Once the push is through, the tags are no longer waiting.
fn push_with_tags(root: &Path, args: &[&str], progress: &Progress) -> Result<String> {
    let tags: Vec<String> = queued_tags(root)
        .into_iter()
        .filter(|name| git(root, &["rev-parse", "--verify", "--quiet", &format!("refs/tags/{name}")]).is_ok())
        .collect();
    let refspecs: Vec<String> = tags.iter().map(|name| format!("refs/tags/{name}")).collect();
    let mut all = args.to_vec();
    all.extend(refspecs.iter().map(String::as_str));
    let pushed = transfer(root, &all, progress)?;
    let left: Vec<String> = queued_tags(root).into_iter().filter(|name| !tags.contains(name)).collect();
    set_queued_tags(root, &left)?;
    Ok(pushed)
}

/// Pushes the current branch. `force` overwrites the upstream only if it has not moved since
/// the last fetch.
pub fn push_current(root: &Path, force: bool, progress: &Progress) -> Result<String> {
    let branch = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map_err(|_| "Check out a branch before pushing.".to_owned())?;
    let branch = branch.trim_end_matches(['\r', '\n']);
    let remote_key = format!("branch.{branch}.remote");
    let merge_key = format!("branch.{branch}.merge");
    let remote = git(root, &["config", "--get", &remote_key]).ok();
    let merge = git(root, &["config", "--get", &merge_key]).ok();
    match (
        remote.as_deref().map(str::trim_end),
        merge.as_deref().map(str::trim_end),
    ) {
        (Some(remote), Some(destination))
            if destination.starts_with("refs/heads/") && remote != "." =>
        {
            let refspec = format!("HEAD:{destination}");
            let mut args = vec!["-c", "push.followTags=false", "push", "--progress"];
            if force {
                args.push("--force-with-lease");
            }
            args.extend(["--", remote, &refspec]);
            push_with_tags(root, &args, progress)
        }
        (None, None) => {
            let refspec = format!("HEAD:refs/heads/{branch}");
            push_with_tags(
                root,
                &[
                    "-c",
                    "push.followTags=false",
                    "push",
                    "--progress",
                    "--set-upstream",
                    "--",
                    "origin",
                    &refspec,
                ],
                progress,
            )
        }
        _ => Err(
            "This branch has an incomplete or local upstream. Choose a remote upstream in Git."
                .into(),
        ),
    }
}

/// Whether `git ls-files --unmerged -z` lists a version of the file for this side: stage 2
/// is the current branch, stage 3 the incoming one.
fn has_side(stages: &str, stage: u8) -> bool {
    let suffix = format!(" {stage}");
    stages.split_terminator('\0').any(|entry| {
        entry
            .split_once('\t')
            .is_some_and(|(header, _)| header.ends_with(&suffix))
    })
}

/// Makes a conflicted file what one side has. A side that deleted the file has no version
/// to check out, so taking it removes the file.
pub fn take_side(root: &Path, path: &str, incoming: bool) -> Result<String> {
    let stages = git(root, &["ls-files", "--unmerged", "-z", "--", path])?;
    if has_side(&stages, if incoming { 3 } else { 2 }) {
        let side = if incoming { "--theirs" } else { "--ours" };
        git(root, &["checkout", side, "--", path])
    } else {
        git(root, &["rm", "--quiet", "--", path])
    }
}

pub fn conflict_sides(root: &Path, path: &str) -> Result<(String, String)> {
    let stages = git(root, &["ls-files", "--unmerged", "-z", "--", path])?;
    let load = |stage: u8| -> Result<String> {
        if !has_side(&stages, stage) {
            return Ok("This side deleted the file.".into());
        }
        preview(root, &["show", &format!(":{stage}:{path}")])
            .map(|p| {
                if p.truncated {
                    format!("{}\n[Preview limited]", p.text)
                } else {
                    p.text
                }
            })
            .or_else(|_| Ok("This side cannot be displayed as text.".into()))
    };
    Ok((load(2)?, load(3)?))
}

/// Lines of a conflicted file the window shows.
const WORKING_LINES: usize = 1200;

/// A conflicted file as it is on disk, with Git's conflict markers still in it.
#[derive(Default, PartialEq)]
pub struct WorkingCopy {
    /// The start of the file: at most `WORKING_LINES` lines and a preview's worth of bytes.
    pub text: String,
    /// Conflicts still marked in the whole file, not only in `text`.
    pub conflicts: usize,
    pub truncated: bool,
}

/// Which conflict marker a line is: `<` opens a conflict, `|` starts the common ancestor,
/// `=` divides the two sides and `>` closes it. Git writes each as seven characters at the
/// start of the line, followed by nothing or a space.
pub fn conflict_marker(line: &str) -> Option<char> {
    marker(line.as_bytes()).map(char::from)
}

fn marker(line: &[u8]) -> Option<u8> {
    let mark = *line.first()?;
    if !b"<|=>".contains(&mark) || line.len() < 7 || line[..7].iter().any(|byte| *byte != mark) {
        return None;
    }
    let rest = &line[7..];
    (rest.first() == Some(&b' ') || rest.iter().all(u8::is_ascii_whitespace)).then_some(mark)
}

/// Reads a conflicted file once, a line at a time: every line is counted, only the start of
/// the file is kept. A side that deleted the file leaves nothing on disk, which reads as empty.
pub fn working_copy(root: &Path, path: &str) -> WorkingCopy {
    let mut copy = WorkingCopy::default();
    let Ok(file) = std::fs::File::open(root.join(path)) else {
        return copy;
    };
    let mut reader = BufReader::new(file);
    let (mut line, mut kept, mut lines) = (Vec::new(), Vec::new(), 0);
    loop {
        line.clear();
        match reader.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if marker(&line) == Some(b'<') {
            copy.conflicts += 1;
        }
        if copy.truncated {
            continue;
        }
        if lines == WORKING_LINES || kept.len() + line.len() > PREVIEW_BYTES {
            copy.truncated = true;
        } else {
            kept.extend_from_slice(&line);
            lines += 1;
        }
    }
    copy.text = String::from_utf8_lossy(&kept).into_owned();
    copy
}

/// The patch for one line of a working-tree hunk. Staging applies it to the index, where the
/// hunk's other additions do not exist yet; discarding reverses it on the file, where they do,
/// so `discard` keeps them as context and leaves out the other removals instead.
pub fn line_patch(file_header: &str, hunk: &str, index: usize, discard: bool) -> Option<String> {
    let mut source = hunk.split_terminator('\n');
    let range = source
        .next()?
        .split_whitespace()
        .nth(1)?
        .strip_prefix('-')?;
    let start: u32 = range.split(',').next()?.parse().ok()?;
    if start == 0
        || hunk.contains("\\ No newline at end of file")
        || file_header.contains("\nold mode ")
        || file_header.contains("\nnew mode ")
    {
        return None;
    }
    let mut body = String::new();
    let (mut old_count, mut new_count, mut context) = (0, 0, 0);
    let mut selected = false;
    for (line_index, line) in source.enumerate() {
        let (prefix, text) = line.split_at_checked(1)?;
        let keep = match (prefix, line_index == index) {
            (" ", _) => " ",
            ("-", true) | ("+", true) => {
                selected = true;
                prefix
            }
            ("-", false) if discard => continue,
            ("-", false) => " ",
            ("+", false) if discard => " ",
            ("+", false) => continue,
            _ => return None,
        };
        old_count += u32::from(keep != "+");
        new_count += u32::from(keep != "-");
        context += u32::from(keep == " ");
        body.push_str(keep);
        body.push_str(text);
        body.push('\n');
    }
    if !selected || context == 0 {
        return None;
    }
    let new_start = if new_count == 0 {
        start.saturating_sub(1)
    } else {
        start
    };
    Some(format!(
        "{file_header}@@ -{start},{old_count} +{new_start},{new_count} @@\n{body}"
    ))
}

/// One likely secret in a line that was added. `value` is already masked for display.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secret {
    pub path: String,
    pub line: u32,
    pub kind: &'static str,
    pub value: String,
}

/// What GitDesk's X-Ray page found in the repository.
#[derive(Default)]
pub struct Xray {
    /// The largest files tracked at HEAD, biggest first.
    pub biggest: Vec<(String, u64)>,
    /// Local branches whose newest commit is old: name, date, and whether HEAD contains it.
    pub stale: Vec<(String, String, bool)>,
    /// Commits still in the reflog but on no branch.
    pub lost: Vec<Lost>,
    /// Secrets in the staged and unstaged changes, and in new files.
    pub secrets: Vec<Secret>,
    /// Worktrees whose folder is gone.
    pub prunable: Vec<String>,
}

/// A commit the reflog remembers but no ref keeps.
#[derive(Clone)]
pub struct Lost {
    pub id: String,
    pub short: String,
    pub date: String,
    pub subject: String,
    pub action: String,
    pub author: String,
}

/// What a push would send: the commits, the files, and the secrets among them.
pub struct Dossier {
    pub commits: Vec<(String, String, String)>,
    pub files: Vec<(char, String)>,
    pub secrets: Vec<Secret>,
}

fn masked(value: &str) -> String {
    let count = value.chars().count();
    if count <= 12 {
        return value.to_owned();
    }
    let start: String = value.chars().take(4).collect();
    let end: String = value.chars().skip(count - 4).collect();
    format!("{start}…{end}")
}

/// Credentials worth stopping for. Specific tokens come before the generic assignment, so a
/// line that is both is named once, by its kind.
static SECRET_PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"\bAKIA[0-9A-Z]{16}\b", "AWS access key"),
        (r"\bgh[pousr]_[A-Za-z0-9]{36,}\b", "GitHub token"),
        (r"\bgithub_pat_[A-Za-z0-9_]{22,}\b", "GitHub token"),
        (r"\bsk-ant-[A-Za-z0-9_-]{20,}\b", "Anthropic key"),
        (r"\bsk_live_[A-Za-z0-9]{16,}\b", "Stripe live key"),
        (r"\bsk-[A-Za-z0-9]{20,}\b", "API key"),
        (r"\bxox[baprs]-[A-Za-z0-9-]{10,}\b", "Slack token"),
        (r"\bAIza[0-9A-Za-z_-]{35}\b", "Google API key"),
        (r"-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----", "Private key"),
        (
            r#"(?i)\b(?:api[_-]?key|secret|token|password|passwd)\b\s*[:=]\s*["']?[A-Za-z0-9_\-/+=.]{16,}"#,
            "Credential",
        ),
    ]
    .map(|(pattern, kind)| (Regex::new(pattern).expect("a valid secret pattern"), kind))
    .to_vec()
});

fn scan_line(text: &str, path: &str, line: u32) -> Option<Secret> {
    let mut found = Vec::new();
    for (pattern, kind) in SECRET_PATTERNS.iter() {
        // The generic assignment adds nothing when a named token already matched.
        if *kind == "Credential" && !found.is_empty() {
            continue;
        }
        for hit in pattern.find_iter(text) {
            found.push((*kind, masked(hit.as_str())));
        }
    }
    let (kind, value) = found.into_iter().next()?;
    Some(Secret {
        path: path.to_owned(),
        line,
        kind,
        value,
    })
}

fn scan_diff(diff: &str) -> Vec<Secret> {
    let mut path = String::new();
    let mut line = 0u32;
    let mut found = Vec::new();
    for raw in diff.lines() {
        let raw = raw.trim_end_matches('\r');
        if let Some(next) = raw.strip_prefix("+++ b/") {
            path = next.to_owned();
            continue;
        }
        if raw.starts_with("+++ ") || raw.starts_with("--- ") {
            continue;
        }
        if let Some(next) = raw.strip_prefix("@@").and_then(|rest| rest.split('+').nth(1)) {
            line = next
                .split([',', ' '])
                .next()
                .and_then(|value| value.parse().ok())
                .unwrap_or(1);
            continue;
        }
        if let Some(text) = raw.strip_prefix('+') {
            if !path.is_empty()
                && let Some(secret) = scan_line(text, &path, line)
            {
                found.push(secret);
            }
            line += 1;
        }
    }
    found
}

/// Reads the added lines of a diff for secrets. Only added lines count: a key that was
/// already committed is not news.
fn secrets_in(root: &Path, args: &[&str]) -> Result<Vec<Secret>> {
    let diff = git(root, args)?;
    Ok(scan_diff(&diff))
}

pub fn staged_secrets(root: &Path) -> Result<Vec<Secret>> {
    secrets_in(
        root,
        &["diff", "--cached", "--unified=0", "--no-color", "--no-ext-diff"],
    )
}

fn untracked(root: &Path) -> Vec<Secret> {
    let Ok(list) = git(root, &["ls-files", "--others", "--exclude-standard", "-z"]) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for path in list.split_terminator('\0').take(200) {
        let Ok(bytes) = std::fs::read(root.join(path)) else {
            continue;
        };
        if bytes.len() > 1_000_000 || bytes.contains(&0) {
            continue;
        }
        let text = String::from_utf8_lossy(&bytes);
        for (ix, line) in text.lines().enumerate() {
            if let Some(secret) = scan_line(line, path, ix as u32 + 1) {
                found.push(secret);
            }
        }
    }
    found
}

/// Secrets in everything not committed: staged, unstaged and new files.
pub fn work_secrets(root: &Path) -> Result<Vec<Secret>> {
    let mut found = secrets_in(
        root,
        &["diff", "--unified=0", "--no-color", "--no-ext-diff"],
    )?;
    found.extend(staged_secrets(root)?);
    found.extend(untracked(root));
    found.sort_by(|a, b| (&a.path, a.line, a.kind).cmp(&(&b.path, b.line, b.kind)));
    found.dedup_by(|a, b| a.path == b.path && a.line == b.line);
    Ok(found)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

/// The largest tracked file, an old branch, a commit on no branch, and a secret in the
/// working tree: what a doctor would look at before anything goes wrong.
pub fn xray(root: &Path) -> Result<Xray> {
    let mut report = Xray::default();
    let current = git(root, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .unwrap_or_default()
        .trim()
        .to_owned();
    if let Ok(tree) = git(root, &["ls-tree", "-r", "-l", "-z", "HEAD"]) {
        for entry in tree.split_terminator('\0') {
            if let Some((meta, path)) = entry.split_once('\t')
                && let Some(size) = meta.split_whitespace().nth(3).and_then(|v| v.parse().ok())
                && size >= 256 * 1024
            {
                report.biggest.push((path.to_owned(), size));
            }
        }
        report.biggest.sort_by(|a, b| b.1.cmp(&a.1));
        report.biggest.truncate(20);
    }
    let merged: HashSet<String> = git(root, &["branch", "--merged", "HEAD", "--format=%(refname:short)"])
        .map(|output| lines(output).into_iter().collect())
        .unwrap_or_default();
    if let Ok(output) = git(
        root,
        &[
            "for-each-ref",
            "--sort=committerdate",
            "--format=%(refname:short)%09%(committerdate:short)%09%(committerdate:unix)",
            "refs/heads/",
        ],
    ) {
        let cutoff = unix_now().saturating_sub(90 * 24 * 60 * 60);
        for entry in lines(output) {
            let fields: Vec<&str> = entry.split('\t').collect();
            let [name, date, at] = fields.as_slice() else {
                continue;
            };
            if *name == current || matches!(*name, "main" | "master") {
                continue;
            }
            if at.parse::<u64>().unwrap_or(u64::MAX) > cutoff {
                continue;
            }
            report
                .stale
                .push(((*name).to_owned(), (*date).to_owned(), merged.contains(*name)));
            if report.stale.len() == 20 {
                break;
            }
        }
    }
    let reachable: HashSet<String> = git(root, &["rev-list", "--all"])
        .map(|output| lines(output).into_iter().collect())
        .unwrap_or_default();
    let mut seen: HashSet<String> = HashSet::new();
    if let Ok(output) = git(
        root,
        &[
            "reflog",
            "-n",
            "500",
            "--date=short",
            "--format=%H%x00%h%x00%an%x00%cd%x00%gs",
            "HEAD",
        ],
    ) {
        for entry in output.lines() {
            let fields: Vec<&str> = entry.split('\0').collect();
            let [id, short, author, date, action] = fields.as_slice() else {
                continue;
            };
            if !seen.insert((*id).to_owned()) || reachable.contains(*id) {
                continue;
            }
            report.lost.push(Lost {
                id: (*id).to_owned(),
                short: (*short).to_owned(),
                date: (*date).to_owned(),
                subject: git(root, &["show", "-s", "--format=%s", id])
                    .unwrap_or_default()
                    .trim()
                    .to_owned(),
                action: (*action).to_owned(),
                author: (*author).to_owned(),
            });
            if report.lost.len() == 20 {
                break;
            }
        }
    }
    // Objects no ref and no reflog remembers, which the reflog walk above cannot see.
    if report.lost.len() < 20
        && let Ok(output) = git(root, &["fsck", "--unreachable", "--no-reflogs", "--no-progress"])
    {
        for line in output.lines() {
            let Some(id) = line.strip_prefix("unreachable commit ") else {
                continue;
            };
            if !seen.insert(id.to_owned()) || reachable.contains(id) {
                continue;
            }
            let meta = git(root, &["show", "-s", "--date=short", "--format=%an%x00%cd%x00%s", id])
                .unwrap_or_default();
            let fields: Vec<&str> = meta.trim().split('\0').collect();
            let [author, date, subject] = fields.as_slice() else {
                continue;
            };
            report.lost.push(Lost {
                id: id.to_owned(),
                short: id.chars().take(7).collect(),
                date: (*date).to_owned(),
                subject: (*subject).to_owned(),
                action: "dangling".to_owned(),
                author: (*author).to_owned(),
            });
            if report.lost.len() == 20 {
                break;
            }
        }
    }
    // Worktrees Git still lists although their folder is gone.
    if let Ok(output) = git(root, &["worktree", "list", "--porcelain"]) {
        let mut path = None;
        for line in output.lines() {
            if let Some(found) = line.strip_prefix("worktree ") {
                path = Some(found.to_owned());
            } else if line.starts_with("prunable") {
                report.prunable.extend(path.take());
            }
        }
        report.prunable.truncate(20);
    }
    report.secrets = work_secrets(root)?;
    Ok(report)
}

/// Creates `name` at `id` without switching to it, so the current work stays put.
pub fn restore_commit(root: &Path, name: &str, id: &str) -> Result<String> {
    git(root, &["check-ref-format", "--branch", name])?;
    git(root, &["branch", "--", name, id])
}

/// The empty tree of this repository's hash algorithm, so an unpublished branch can be
/// compared against nothing.
fn empty_tree(root: &Path) -> Result<String> {
    let mut command = process("git", root);
    command.args(["mktree"]);
    feed(command, "git", "")
}

/// Everything a push would send: commits, files and secrets. `upstream` empty means the
/// branch has never been pushed.
pub fn push_dossier(root: &Path, upstream: &str) -> Result<Dossier> {
    let base = if upstream.is_empty() {
        empty_tree(root)?.trim().to_owned()
    } else {
        git(root, &["rev-parse", "--verify", upstream])?.trim().to_owned()
    };
    let range = format!("{base}..HEAD");
    let commits = git(root, &["log", "--format=%h%x00%an%x00%s", &range])?
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\0').collect();
            let [short, author, subject] = fields.as_slice() else {
                return None;
            };
            Some(((*short).to_owned(), (*author).to_owned(), (*subject).to_owned()))
        })
        .collect();
    let files = git(root, &["diff", "--name-status", "--no-renames", &range])?
        .lines()
        .filter_map(|line| {
            let (kind, path) = line.split_once('\t')?;
            Some((kind.chars().next()?, path.to_owned()))
        })
        .collect();
    let secrets = secrets_in(
        root,
        &["diff", "--unified=0", "--no-color", "--no-ext-diff", &range],
    )?;
    Ok(Dossier {
        commits,
        files,
        secrets,
    })
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    #[test]
    fn a_folder_that_is_gone_is_named_in_plain_words() {
        let gone = std::env::temp_dir().join(format!("gitdesk-gone-{}", std::process::id()));
        let error = snapshot(&gone).err().expect("no folder, no repository");
        assert!(error.starts_with("The folder gitdesk-gone-"), "{error}");
        assert!(error.contains("no longer exists"), "{error}");
    }
    #[test]
    fn a_conflicted_file_is_counted_whole_and_kept_only_in_part() {
        // Look-alikes in ordinary text are not markers.
        assert_eq!(conflict_marker("<<<<<<<< eight"), None);
        assert_eq!(conflict_marker("<<<<<<<HEAD"), None);
        assert_eq!(conflict_marker("======="), Some('='));
        assert_eq!(conflict_marker("=======\r"), Some('='));
        assert_eq!(conflict_marker(">>>>>>> topic"), Some('>'));
        assert_eq!(conflict_marker("|||||||"), Some('|'));

        let root = std::env::temp_dir().join(format!("gitdesk-working-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let conflict = "<<<<<<< HEAD\r\nours\r\n||||||| base\r\nold\r\n=======\r\ntheirs\r\n>>>>>>> topic\r\n";
        let long = format!("{conflict}{}{conflict}", "line\n".repeat(WORKING_LINES));
        std::fs::write(root.join("long.txt"), &long).unwrap();
        let copy = working_copy(&root, "long.txt");
        // The second conflict is past what is kept, and is still counted.
        assert_eq!(copy.conflicts, 2);
        assert!(copy.truncated);
        assert_eq!(copy.text.lines().count(), WORKING_LINES);

        std::fs::write(root.join("clean.txt"), "all resolved\n").unwrap();
        let copy = working_copy(&root, "clean.txt");
        assert_eq!((copy.conflicts, copy.truncated), (0, false));
        assert_eq!(copy.text, "all resolved\n");
        assert!(working_copy(&root, "deleted.txt") == WorkingCopy::default());
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn exact_limits_are_complete_and_partial_lines_are_never_returned() {
        let lines = "a\n".repeat(PREVIEW_LINES);
        assert_eq!(
            read_preview(lines.as_bytes()).unwrap(),
            (lines.as_bytes().to_vec(), false)
        );
        assert_eq!(
            read_preview(format!("{lines}more\n").as_bytes()).unwrap(),
            (lines.into_bytes(), true)
        );
        let long = "x".repeat(PREVIEW_BYTES);
        assert_eq!(
            read_preview(long.as_bytes()).unwrap(),
            (long.as_bytes().to_vec(), false)
        );
        assert_eq!(
            read_preview(format!("ok\n{long}").as_bytes()).unwrap(),
            (b"ok\n".to_vec(), true)
        );
    }
}

#[cfg(test)]
mod changed_files_tests {
    use super::{
        ChangedFiles, Commit, FileRow, Plan, Rewrite, Snapshot, Transfer, backup, blame,
        first_bad_commit, fit, format_blame, ignore_pattern, ignore_revision, pickaxe,
        push_dossier, restore_commit, staged_secrets, stash_paths, transfer_line, worktree_status,
        xray,
    };

    #[test]
    fn transfer_publishes_progress_and_returns_what_git_said_on_failure() {
        let _alone = ONE_TRANSFER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = std::env::temp_dir().join(format!("gitdesk-transfer-{}", std::process::id()));
        let source = root.join("source");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("file.txt"), "text").unwrap();
        let commit = [
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "-m",
            "First",
        ];
        for args in [&["init", "--quiet"][..], &["add", "--", "file.txt"], &commit] {
            super::git(&source, args).unwrap();
        }
        // A file URL makes Git transfer a pack, as it does over the network.
        let url = |folder: &str| {
            let path = root.join(folder).to_str().unwrap().replace('\\', "/");
            format!("file:///{}", path.trim_start_matches('/'))
        };
        let progress = super::Progress::default();
        let clone = |from: &str, to: &str| {
            let args = ["clone", "--progress", "--", &url(from), to];
            super::transfer(&root, &args, &progress)
        };
        clone("source", "copy").unwrap();
        assert!(root.join("copy").join("file.txt").is_file());
        assert!(super::latest(&progress).is_some());
        assert!(clone("missing", "none").unwrap_err().contains("missing"));

        // A server that accepts the connection and never answers: the transfer waits for
        // good, until it is cancelled.
        let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/none.git", silent.local_addr().unwrap());
        let (done, waiting) = std::sync::mpsc::channel();
        let (folder, progress) = (root.clone(), progress.clone());
        std::thread::spawn(move || {
            let args = ["clone", "--progress", "--", &address, "stuck"];
            let _ = done.send(super::transfer(&folder, &args, &progress));
        });
        // Long enough for Git to hand the connection to its helper program.
        std::thread::sleep(std::time::Duration::from_secs(2));
        super::cancel();
        let ended = waiting.recv_timeout(std::time::Duration::from_secs(30));
        assert_eq!(ended.expect("the transfer did not stop"), Err("Cancelled.".into()));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Cancelling stops whichever transfer is running, as the app runs one at a time. Tests
    /// that transfer hold this, so that one does not cancel another's.
    static ONE_TRANSFER: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// A new repository that can commit, with one committed file.
    fn repository(name: &str, file: &str, text: &str) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("gitdesk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(file), text).unwrap();
        for args in [
            &["init", "--quiet", "--initial-branch=main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.com"],
            &["config", "commit.gpgsign", "false"],
            &["config", "core.autocrlf", "false"],
            &["add", "--", file],
            &["commit", "--quiet", "-m", "First"],
        ] {
            super::git(&root, args).unwrap();
        }
        root
    }

    #[test]
    fn only_added_lines_are_scanned_for_secrets() {
        let root = repository("secrets", "app.txt", "key = old\n");
        let text = "key = old\nkey = ⟦APIKEY_27sbwkh4mzq1x9de⟧\n"
            .replace("⟦APIKEY_", "sk_live_")
            .replace('⟧', "");
        std::fs::write(root.join("app.txt"), &text).unwrap();
        super::git(&root, &["add", "--", "app.txt"]).unwrap();
        let found = staged_secrets(&root).unwrap();
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!((found[0].line, found[0].kind), (2, "Stripe live key"));
        assert!(found[0].value.contains('…'), "the value is masked");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_commit_reset_away_is_lost_and_can_be_restored() {
        let root = repository("lost", "app.txt", "one\n");
        std::fs::write(root.join("app.txt"), "one\ntwo\n").unwrap();
        super::git(&root, &["commit", "-am", "Second"]).unwrap();
        let tip = super::git(&root, &["rev-parse", "HEAD"]).unwrap().trim().to_owned();
        super::git(&root, &["reset", "--hard", "HEAD~1"]).unwrap();
        let report = xray(&root).unwrap();
        assert!(report.lost.iter().any(|lost| lost.id == tip), "the commit is on no branch");
        restore_commit(&root, "recovered", &tip).unwrap();
        let branches = super::git(&root, &["branch", "--list", "recovered"]).unwrap();
        assert!(branches.contains("recovered"));
        assert!(xray(&root).unwrap().lost.iter().all(|lost| lost.id != tip));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_push_dossier_lists_what_never_was_pushed() {
        let root = repository("dossier", "app.txt", "one\n");
        std::fs::write(root.join("app.txt"), "one\ntoken = sk_live_h7ygrzjxq1w2e3r4\n".replace("⟦APIKEY_", "sk_live_").replace('⟧', "")).unwrap();
        super::git(&root, &["commit", "-am", "Add token"]).unwrap();
        let dossier = push_dossier(&root, "").unwrap();
        assert_eq!(dossier.commits.len(), 2);
        assert!(dossier.files.iter().any(|(kind, path)| *kind == 'A' && path == "app.txt"));
        assert!(dossier.secrets.iter().any(|secret| secret.line == 2));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_pickaxe_search_finds_the_commits_that_changed_a_line() {
        let root = repository("pickaxe", "app.txt", "nothing\n");
        std::fs::write(root.join("app.txt"), "walrus\n").unwrap();
        super::git(&root, &["commit", "-am", "Add walrus"]).unwrap();
        std::fs::write(root.join("app.txt"), "nothing\n").unwrap();
        super::git(&root, &["commit", "-am", "Drop walrus"]).unwrap();
        let hits = pickaxe(&root, "walrus").unwrap();
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert_eq!(pickaxe(&root, "narwhal").unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_marked_formatting_commit_is_stepped_over_by_blame() {
        let root = repository("format", "app.txt", "one\ntwo\n");
        std::fs::write(root.join("app.txt"), "one\nTWO\n").unwrap();
        super::git(
            &root,
            &["-c", "user.name=Format", "commit", "-am", "Format everything"],
        )
        .unwrap();
        let formatting = super::git(&root, &["rev-parse", "HEAD"]).unwrap().trim().to_owned();
        ignore_revision(&root, &formatting).unwrap();
        assert!(ignore_revision(&root, &formatting).unwrap().contains("already"));
        let listed = std::fs::read_to_string(root.join(super::BLAME_IGNORE)).unwrap();
        assert_eq!(listed.matches(&formatting).count(), 1);
        assert!(blame(&root, "app.txt", false).unwrap().contains("Format"));
        assert!(!blame(&root, "app.txt", true).unwrap().contains("Format"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_dangling_commit_is_found_and_restored() {
        let root = repository("dangling", "app.txt", "one\n");
        let id = super::git(&root, &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "Loose"])
            .unwrap()
            .trim()
            .to_owned();
        let report = xray(&root).unwrap();
        assert!(
            report.lost.iter().any(|lost| lost.id == id && lost.action == "dangling"),
            "{:?}",
            report.lost.len()
        );
        restore_commit(&root, "recovered-loose", &id).unwrap();
        assert!(!xray(&root).unwrap().lost.iter().any(|lost| lost.id == id));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn stashing_selected_paths_leaves_the_rest_of_the_tree_alone() {
        let root = repository("stash-some", "app.txt", "one\n");
        std::fs::write(root.join("app.txt"), "one\ntwo\n").unwrap();
        std::fs::write(root.join("other.txt"), "new\n").unwrap();
        stash_paths(&root, &["other.txt".to_owned()]).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("app.txt")).unwrap(), "one\ntwo\n");
        assert!(!root.join("other.txt").exists());
        assert!(super::git(&root, &["stash", "list"]).unwrap().contains("WIP on"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_worktree_is_reported_and_pruned() {
        let root = repository("worktree", "app.txt", "one\n");
        let worktree = root.with_extension("wt");
        super::git(&root, &["worktree", "add", "--quiet", worktree.to_str().unwrap()]).unwrap();
        std::fs::remove_dir_all(&worktree).unwrap();
        assert!(xray(&root).unwrap().prunable.iter().any(|path| path.ends_with(".wt")));
        super::git(&root, &["worktree", "prune"]).unwrap();
        assert!(xray(&root).unwrap().prunable.is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn blame_names_the_day_and_author_of_every_line() {
        let porcelain = [
            "9a8b7c6d5e4f3a2b1c0f9e8d7c6b5a4f3e2d1c00 1 1 1",
            "author Jarvis095",
            "author-time 1709164800",
            "author-tz +0000",
            "summary Fix the widget",
            "\tfirst line",
            "1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e 2 2 1",
            "author Someone Else",
            "author-time 1709251200",
            "\tsecond line",
            "9a8b7c6d5e4f3a2b1c0f9e8d7c6b5a4f3e2d1c00 3 3 1",
            "\tthird line",
        ]
        .join("\n");
        let rows = format_blame(&porcelain);
        // 1709164800 seconds is 2024-02-29. The third line belongs to the first commit again,
        // which Git does not describe twice, and must not take the second commit's author.
        let (first, second) = (fit("Jarvis095", 17), fit("Someone Else", 17));
        assert_eq!(
            rows,
            format!(
                "2024-02-29 9a8b7c6 {first} first line\n2024-03-01 1b2c3d4 {second} second line\n2024-02-29 9a8b7c6 {first} third line\n"
            )
        );
    }

    #[test]
    fn a_finished_bisect_names_the_culprit() {
        let report = [
            "9a8b7c6d5e4f3a2b1c0f9e8d7c6b5a4f3e2d1c00 is the first bad commit",
            "commit 9a8b7c6d5e4f3a2b1c0f9e8d7c6b5a4f3e2d1c00",
        ]
        .join("\n");
        assert_eq!(
            first_bad_commit(&report),
            Some("9a8b7c6d5e4f3a2b1c0f9e8d7c6b5a4f3e2d1c00")
        );
        // Newer Git marks the side it named.
        assert_eq!(
            first_bad_commit("b1b335e6dc191e88e1e04c1a2ff3729d16a9b8ea is the first 'bad' commit"),
            Some("b1b335e6dc191e88e1e04c1a2ff3729d16a9b8ea")
        );
        assert_eq!(first_bad_commit("still walking"), None);
    }

    #[test]
    fn a_backup_ref_is_not_created_when_there_is_nothing_to_save() {
        let root = repository("backup", "notes.txt", "a\n");
        std::fs::write(root.join("notes.txt"), "a\nb\n").unwrap();
        let backed = backup(&root).unwrap();
        assert!(backed.is_some(), "{backed:?}");
        // Back to what the last commit holds: nothing to back up, though the index is stale.
        std::fs::write(root.join("notes.txt"), "a\n").unwrap();
        assert_eq!(backup(&root).unwrap(), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn only_the_branch_s_own_commits_can_be_squashed_or_moved() {
        let commit = |id: &str, parents: &[&str]| Commit {
            id: id.into(),
            short: id.into(),
            author: String::new(),
            date: String::new(),
            subject: id.into(),
            parents: parents.iter().map(|parent| parent.to_string()).collect(),
        };
        let mut snapshot = Snapshot {
            commits: vec![
                commit("d", &["c"]),
                commit("c", &["b"]),
                commit("b", &["a"]),
                commit("a", &[]),
            ],
            ..Snapshot::default()
        };
        assert_eq!(
            snapshot.rewrite("c", Rewrite::Squash),
            Some(Plan {
                base: Some("a".into()),
                oldest: "b".into(),
                todo: "pick b\nsquash c\npick d\n".into(),
            })
        );
        // Only the two that trade places are replayed when nothing is newer than them.
        let later = snapshot.rewrite("c", Rewrite::Later).unwrap();
        assert_eq!((later.todo.as_str(), later.base.as_deref()), ("pick d\npick c\n", Some("b")));
        // Trading places with the first commit of all starts the rebase at the root.
        let earlier = snapshot.rewrite("b", Rewrite::Earlier).unwrap();
        assert_eq!((earlier.todo.as_str(), earlier.base), ("pick b\npick a\npick c\npick d\n", None));
        // Nothing is before the first commit or after the newest.
        assert_eq!(snapshot.rewrite("a", Rewrite::Squash), None);
        assert_eq!(snapshot.rewrite("d", Rewrite::Later), None);

        // A run of commits is one stretch of the list, and folds into its oldest.
        let ids = |run: &[&str]| run.iter().map(|id| id.to_string()).collect::<Vec<_>>();
        assert_eq!(snapshot.run("b", "d"), Some(ids(&["d", "c", "b"])));
        assert_eq!(snapshot.run("x", "d"), None);
        let folded = snapshot.squash_into("a", &ids(&["c", "b"])).unwrap();
        assert_eq!((folded.todo.as_str(), folded.base), ("pick a\nsquash b\nsquash c\npick d\n", None));
        assert_eq!(snapshot.squash_into("c", &[]), None);
        assert_eq!(snapshot.squash_into("c", &ids(&["c"])), None);
        // Commits apart from each other fold too, and only what changes is replayed.
        let apart = snapshot.squash_into("b", &ids(&["d"])).unwrap();
        assert_eq!((apart.todo.as_str(), apart.base.as_deref()), ("pick b\nsquash d\npick c\n", Some("a")));
        // Dropped above or below another commit, commits keep their own order.
        let above = snapshot.place(&ids(&["d"]), "a", true).unwrap();
        assert_eq!((above.todo.as_str(), above.base.as_deref()), ("pick d\npick b\npick c\n", Some("a")));
        let first = snapshot.place(&ids(&["d", "b"]), "a", false).unwrap();
        assert_eq!((first.todo.as_str(), first.base), ("pick b\npick d\npick a\npick c\n", None));
        assert_eq!(snapshot.place(&ids(&["c"]), "b", true), None, "already there");
        assert_eq!(snapshot.place(&ids(&["c"]), "d", false), None, "already there");

        // With `b` and `a` pushed, only `d` and `c` are this branch's to change.
        snapshot.upstream = "origin/main".into();
        snapshot.unpushed = ["d", "c"].map(String::from).into();
        assert!(snapshot.rewrite("d", Rewrite::Squash).is_some());
        assert_eq!(snapshot.rewrite("c", Rewrite::Squash), None);
        assert_eq!(snapshot.rewrite("b", Rewrite::Later), None);
        assert_eq!(snapshot.squash_into("b", &ids(&["c"])), None);
        assert_eq!(snapshot.place(&ids(&["d"]), "b", true), None);
        assert!(snapshot.own("c") && !snapshot.own("b"));
        // A merge is not replayed, nor anything under it, and no run crosses it.
        snapshot.commits[1].parents.push("x".into());
        assert_eq!(snapshot.rewrite("d", Rewrite::Squash), None);
        assert_eq!(snapshot.run("b", "d"), None);
        snapshot.commits[1].parents.pop();
        snapshot.operation = Some("Rebase");
        assert_eq!(snapshot.rewrite("d", Rewrite::Squash), None);
    }

    #[test]
    fn commits_are_squashed_and_moved_and_a_failure_changes_nothing() {
        let root = repository("rewrite", "a.txt", "a\n");
        let git = |args: &[&str]| super::git(&root, args).unwrap();
        let commit = |file: &str, text: &str, subject: &str| {
            std::fs::write(root.join(file), text).unwrap();
            git(&["add", file]);
            git(&["commit", "--quiet", "-m", subject, "--", file]);
        };
        for name in ["b", "c", "d"] {
            commit(&format!("{name}.txt"), name, name);
        }
        // Work that is not committed is carried across, staged as it was.
        std::fs::write(root.join("a.txt"), "staged\n").unwrap();
        std::fs::write(root.join("new.txt"), "new\n").unwrap();
        git(&["add", "--all"]);
        std::fs::write(root.join("a.txt"), "edited\n").unwrap();
        let work = "MM a.txt\nA  new.txt\n";
        let status = || git(&["status", "--short"]);
        let subjects = || git(&["log", "--format=%s"]).replace('\n', " ");
        let rewrite = |subject: &str, rewrite| {
            let snapshot = super::snapshot(&root).unwrap();
            let commit = snapshot.commits.iter().find(|c| c.subject == subject).unwrap();
            let plan = snapshot.rewrite(&commit.id, rewrite).expect("an own commit");
            super::apply_rewrite(&root, &plan)
        };
        rewrite("c", Rewrite::Later).unwrap();
        assert_eq!(subjects(), "c d b First ");
        rewrite("c", Rewrite::Earlier).unwrap();
        assert_eq!(subjects(), "d c b First ");
        rewrite("d", Rewrite::Squash).unwrap();
        assert_eq!(subjects(), "c b First ");
        assert_eq!(git(&["log", "-1", "--format=%B"]).trim_end(), "c\n\nd");
        assert!(root.join("c.txt").is_file() && root.join("d.txt").is_file());
        assert_eq!(status(), work);

        // Several commits become one, and are repeated on another branch as they were.
        git(&["branch", "copy", "HEAD~2"]);
        commit("e.txt", "e", "e");
        commit("f.txt", "f", "f");
        let snapshot = super::snapshot(&root).unwrap();
        let id = |subject: &str| snapshot.commits.iter().find(|c| c.subject == subject).unwrap().id.clone();
        let run = snapshot.run(&id("b"), &id("e")).unwrap();
        let (oldest, rest) = run.split_last().unwrap();
        super::apply_rewrite(&root, &snapshot.squash_into(oldest, rest).unwrap()).unwrap();
        assert_eq!(subjects(), "f b First ");
        assert_eq!(git(&["log", "-1", "--format=%B", "HEAD~1"]).trim_end(), "b\n\nc\n\nd\n\ne");
        assert_eq!(status(), work);
        // The run is newest first. Its two newest go to `copy`, and the work stays behind.
        super::cherry_pick_onto(&root, "copy", "main", &[run[1].clone(), run[0].clone()]).unwrap();
        assert_eq!(subjects(), "e c First ");
        assert_eq!(status(), "");
        git(&["switch", "--quiet", "main"]);
        git(&["stash", "pop", "--quiet", "--index"]);
        assert_eq!(status(), work);

        // Two commits that each need the other's lines cannot trade places.
        commit("b.txt", "one\n", "one");
        commit("b.txt", "two\n", "two");
        let error = rewrite("two", Rewrite::Earlier).unwrap_err();
        assert!(error.starts_with("Nothing was changed"), "{error}");
        assert_eq!(subjects(), "two one f b First ");
        assert_eq!(super::operation(&root), None);
        assert_eq!(status(), work);
        assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "edited\n");
        assert!(git(&["stash", "list"]).is_empty());

        // Another branch that has the commits would be left with the old copies.
        git(&["branch", "other", "HEAD~1"]);
        let error = rewrite("two", Rewrite::Squash).unwrap_err();
        assert!(error.starts_with("other also has these commits"), "{error}");
        assert_eq!(subjects(), "two one f b First ");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn work_is_brought_along_or_left_behind_when_the_branch_changes() {
        let root = repository("switch", "a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n");
        let git = |args: &[&str]| super::git(&root, args).unwrap();
        // `apart` changes the first line of the file; `main` is about to change its last.
        git(&["switch", "--quiet", "-c", "apart"]);
        std::fs::write(root.join("a.txt"), "one\n2\n3\n4\n5\n6\n7\n8\n").unwrap();
        git(&["commit", "--quiet", "-am", "apart"]);
        git(&["switch", "--quiet", "main"]);
        git(&["branch", "same"]);
        let edit = || std::fs::write(root.join("a.txt"), "1\n2\n3\n4\n5\n6\n7\neight\n").unwrap();
        let to = |branch: &str, carry| {
            let from = git(&["branch", "--show-current"]);
            let args = ["switch", "--", branch].map(String::from);
            super::switch(&root, &args, from.trim(), carry)
        };
        let file = || std::fs::read_to_string(root.join("a.txt")).unwrap();

        // A stash takes new files out of the tree, and gives them back.
        edit();
        std::fs::write(root.join("new.txt"), "new\n").unwrap();
        super::stash(&root, None).unwrap();
        assert_eq!(git(&["status", "--short"]), "");
        git(&["stash", "pop", "--quiet"]);
        assert_eq!(git(&["status", "--short"]), " M a.txt\n?? new.txt\n");

        to("same", super::Carry::Leave).unwrap();
        assert_eq!(git(&["status", "--short"]), "");
        assert_eq!(git(&["stash", "list", "--format=%gs"]), "On main: Changes left on main\n");
        git(&["stash", "pop", "--quiet"]);
        assert!(root.join("new.txt").is_file());

        // Git refuses to carry a change into a branch whose copy of the file differs.
        assert!(super::git(&root, &["switch", "apart"]).is_err());
        to("apart", super::Carry::Bring).unwrap();
        assert_eq!(git(&["branch", "--show-current"]), "apart\n");
        assert_eq!(file(), "one\n2\n3\n4\n5\n6\n7\neight\n");
        assert_eq!(git(&["stash", "list"]), "");

        // A branch that is not there leaves the work where it was.
        assert!(to("missing", super::Carry::Leave).is_err());
        assert!(to("missing", super::Carry::Bring).is_err());
        assert_eq!(file(), "one\n2\n3\n4\n5\n6\n7\neight\n");
        assert_eq!(git(&["stash", "list"]), "");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_merge_is_previewed_and_can_be_undone_with_work_in_the_tree() {
        let root = repository("undo", "a.txt", "a\n");
        let git = |args: &[&str]| super::git(&root, args).unwrap();
        let commit = |file: &str, text: &str, subject: &str| {
            std::fs::write(root.join(file), text).unwrap();
            git(&["add", file]);
            git(&["commit", "--quiet", "-m", subject, "--", file]);
        };
        git(&["switch", "--quiet", "-c", "clash"]);
        commit("a.txt", "theirs\n", "theirs");
        git(&["switch", "--quiet", "-c", "side", "main"]);
        commit("b.txt", "b\n", "side");
        git(&["tag", "light"]);
        git(&["tag", "--annotate", "-m", "note", "noted"]);
        git(&["switch", "--quiet", "main"]);
        commit("a.txt", "ours\n", "ours");

        assert_eq!(super::merge_conflicts(&root, "side"), Some(Vec::new()));
        assert_eq!(super::merge_conflicts(&root, "clash"), Some(vec!["a.txt".to_owned()]));
        assert_eq!(super::merge_conflicts(&root, "missing"), None);
        assert_eq!(git(&["status", "--short"]), "");

        // Both kinds of tag name the commit they sit on.
        let side = git(&["rev-parse", "side"]).trim().to_owned();
        let tags = super::snapshot(&root).unwrap().tags;
        assert_eq!(tags, [("light".to_owned(), side.clone()), ("noted".to_owned(), side)]);

        let before = git(&["rev-parse", "HEAD"]).trim().to_owned();
        git(&["merge", "--quiet", "--no-edit", "side"]);
        let after = git(&["rev-parse", "HEAD"]).trim().to_owned();
        std::fs::write(root.join("a.txt"), "staged\n").unwrap();
        git(&["add", "a.txt"]);
        std::fs::write(root.join("a.txt"), "edited\n").unwrap();
        std::fs::write(root.join("new.txt"), "new\n").unwrap();
        let work = "MM a.txt\n?? new.txt\n";
        assert_eq!(git(&["status", "--short"]), work);

        // A branch that has moved on is left alone.
        assert!(super::undo_to(&root, &before, &before).is_err());
        assert_eq!(git(&["rev-parse", "HEAD"]).trim(), after);
        super::undo_to(&root, &before, &after).unwrap();
        assert_eq!(git(&["rev-parse", "HEAD"]).trim(), before);
        assert_eq!(git(&["status", "--short"]), work);
        assert!(!root.join("b.txt").exists());
        assert_eq!(git(&["stash", "list"]), "");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_changed_submodule_lists_its_new_commits() {
        let library = repository("sub-library", "lib.txt", "one\n");
        let root = repository("sub-parent", "a.txt", "a\n");
        let git = |at: &std::path::Path, args: &[&str]| super::git(at, args).unwrap();
        let from = library.to_string_lossy().replace('\\', "/");
        git(&root, &["-c", "protocol.file.allow=always", "submodule", "--quiet", "add", "--", &from, "lib"]);
        git(&root, &["commit", "--quiet", "-m", "Add the library"]);
        let inside = root.join("lib");
        std::fs::write(inside.join("lib.txt"), "two\n").unwrap();
        for args in [
            &["config", "user.name", "Test"][..],
            &["config", "user.email", "test@example.com"],
            &["config", "commit.gpgsign", "false"],
            &["commit", "--quiet", "-am", "Teach the library a second line"],
        ] {
            git(&inside, args);
        }
        let file = super::FileChange {
            path: "lib".into(),
            index: ' ',
            work_tree: 'M',
        };
        let diff = super::diff(&root, &file, false, false, false).unwrap().text;
        assert!(diff.starts_with("Submodule lib "), "{diff}");
        assert!(diff.contains("  > Teach the library a second line"), "{diff}");
        for root in [root, library] {
            let _ = std::fs::remove_dir_all(root);
        }
    }

    #[test]
    fn a_new_repository_starts_with_the_files_asked_for() {
        let parent = std::env::temp_dir().join(format!("gitdesk-starter-{}", std::process::id()));
        std::fs::create_dir_all(&parent).unwrap();
        let license = super::fill_license("Copyright (c) [year] [fullname]\n", &parent);
        assert!(!license.contains("[year]") && license.starts_with("Copyright (c) 2"), "{license}");
        let files = [("README.md", "# demo\n".to_owned()), ("LICENSE", license.clone())];
        let root = super::new_repo(&parent, "demo", &files, false).unwrap();
        let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
        assert_eq!(read("README.md"), "# demo\n");
        assert_eq!(read("LICENSE"), license);
        // Left for the user to commit.
        assert!(super::git(&root, &["rev-parse", "--verify", "--quiet", "HEAD"]).is_err());
        // Nothing is written that was not asked for.
        let plain = super::new_repo(&parent, "plain", &[], true).unwrap();
        assert_eq!(std::fs::read_dir(&plain).unwrap().count(), 1);
        // The first commit needs a Git identity, which a build machine may not have.
        if super::git(&parent, &["config", "user.email"]).is_ok() {
            let committed = super::new_repo(&parent, "committed", &files, true).unwrap();
            let listed = super::git(&committed, &["ls-tree", "--name-only", "HEAD"]).unwrap();
            assert_eq!(listed.lines().collect::<Vec<_>>(), ["LICENSE", "README.md"]);
        }
        assert_eq!(
            [0, 946_684_799, 946_684_800, 951_782_400, 1_700_000_000].map(super::year_of),
            [1970, 1999, 2000, 2000, 2023]
        );
        let _ = std::fs::remove_dir_all(parent);
    }

    #[test]
    fn a_refused_push_goes_to_a_fork_and_keeps_the_original_as_upstream() {
        let _alone = ONE_TRANSFER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(super::push_denied(
            "remote: Permission to octo/demo.git denied to someone.\nfatal: unable to access 'https://github.com/octo/demo.git/': The requested URL returned error: 403"
        ));
        assert!(!super::push_denied("fatal: unable to access 'https://github.com/octo/demo.git/': Could not resolve host: github.com"));

        let root = repository("fork-work", "a.txt", "a\n");
        let git = |args: &[&str]| super::git(&root, args).unwrap();
        let bare = |name: &str| {
            let path = std::env::temp_dir().join(format!("gitdesk-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            let at = path.to_str().unwrap().to_owned();
            super::git(&std::env::temp_dir(), &["init", "--quiet", "--bare", &at]).unwrap();
            at
        };
        let (original, fork) = (bare("fork-original"), bare("fork-copy"));
        git(&["remote", "add", "origin", &original]);
        let progress = super::Progress::default();
        super::push_to_fork(&root, &fork, &progress).unwrap();
        assert_eq!(git(&["remote", "get-url", "upstream"]).trim(), original);
        assert_eq!(git(&["remote", "get-url", "origin"]).trim(), fork);
        assert_eq!(git(&["rev-parse", "--abbrev-ref", "main@{upstream}"]).trim(), "origin/main");
        let pushed = super::git(std::path::Path::new(&fork), &["rev-parse", "main"]).unwrap();
        assert_eq!(pushed, git(&["rev-parse", "HEAD"]));
        // Another fork takes origin's place, and the original is still upstream.
        let second = bare("fork-second");
        super::push_to_fork(&root, &second, &progress).unwrap();
        assert_eq!(git(&["remote", "get-url", "upstream"]).trim(), original);
        assert_eq!(git(&["remote", "get-url", "origin"]).trim(), second);
        let _ = std::fs::remove_dir_all(&root);
        for path in [original, fork, second] {
            let _ = std::fs::remove_dir_all(path);
        }
    }

    #[test]
    fn a_diff_can_show_the_whole_file() {
        let lines: Vec<String> = (1..=40).map(|n| n.to_string()).collect();
        let root = repository("whole", "long.txt", &(lines.join("\n") + "\n"));
        let changed = lines.join("\n").replace("\n20\n", "\ntwenty\n") + "\n";
        std::fs::write(root.join("long.txt"), changed).unwrap();
        let file = super::FileChange {
            path: "long.txt".into(),
            index: ' ',
            work_tree: 'M',
        };
        let diff = |whole| super::diff(&root, &file, false, false, whole).unwrap().text;
        assert!(!diff(false).contains("\n 1\n") && diff(false).contains("\n+twenty\n"));
        assert!(diff(true).contains("\n 1\n") && diff(true).contains("\n 40\n"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_hunk_inside_a_comment_starts_inside_it() {
        use crate::syntax::Open;
        let mut text = String::from("int a;\n/* Notes\n");
        for n in 0..20 {
            text.push_str(&format!("line {n}\n"));
        }
        text.push_str("*/\nint b;\n");
        let root = repository("comment-hunk", "a.c", &text);
        // The change is far below the comment's first line, and so is the hunk.
        std::fs::write(root.join("a.c"), text.replace("line 15", "line fifteen")).unwrap();
        let inside = [[Open::Comment("*/"); 2]];
        let working = super::preview(&root, &["diff", "--no-color", "--", "a.c"]).unwrap();
        assert!(working.text.contains("@@ -15,"), "{}", working.text);
        assert_eq!(working.starts, inside);
        // Staged, the new file is read from Git's store rather than the working tree.
        super::git(&root, &["add", "a.c"]).unwrap();
        std::fs::write(root.join("a.c"), "").unwrap();
        let staged = super::preview(&root, &["diff", "--cached", "--no-color", "--", "a.c"]).unwrap();
        assert_eq!(staged.starts, inside);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn both_sides_of_a_changed_picture_are_read() {
        let root = repository("picture", "logo.PNG", "old");
        std::fs::write(root.join("logo.PNG"), "staged").unwrap();
        super::git(&root, &["add", "--all"]).unwrap();
        std::fs::write(root.join("logo.PNG"), "edited").unwrap();
        let sides = |before, after| {
            let sides = super::image_sides(&root, "logo.PNG", before, after).unwrap();
            sides.map(|side| side.map(|bytes| String::from_utf8(bytes).unwrap()))
        };
        assert_eq!(sides("HEAD", Some("")), [Some("old".into()), Some("staged".into())]);
        assert_eq!(sides("", None), [Some("staged".into()), Some("edited".into())]);
        // The commit that added the file has nothing before it.
        assert_eq!(sides("HEAD^", Some("HEAD")), [None, Some("old".into())]);
        assert!(super::image_sides(&root, "notes.txt", "HEAD", None).is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn one_line_is_staged_alone_whatever_prefix_the_user_set() {
        let root = repository("line", "notes.txt", "a\nb\nc\n");
        super::git(&root, &["config", "diff.noprefix", "true"]).unwrap();
        std::fs::write(root.join("notes.txt"), "a\nB\nc\nd\n").unwrap();
        let file = super::FileChange {
            path: "notes.txt".into(),
            index: ' ',
            work_tree: 'M',
        };
        let diff = super::diff(&root, &file, false, false, false).unwrap().text;
        let (header, hunk) = diff.split_at(diff.find("@@").unwrap());
        // The hunk reads " a", "-b", "+B", " c", "+d"; the last line is the one staged.
        let patch = super::line_patch(header, hunk, 4, false).unwrap();
        super::stage_patch(&root, &patch).unwrap();
        let staged = super::git(&root, &["show", ":notes.txt"]).unwrap();
        assert_eq!(staged, "a\nb\nc\nd\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn one_line_is_discarded_alone() {
        let root = repository("discard-line", "notes.txt", "a\nb\nc\n");
        let file = super::FileChange {
            path: "notes.txt".into(),
            index: ' ',
            work_tree: 'M',
        };
        let read = || std::fs::read_to_string(root.join("notes.txt")).unwrap();
        let line = |index: usize| {
            let diff = super::diff(&root, &file, false, false, false).unwrap().text;
            let (header, hunk) = diff.split_at(diff.find("@@").unwrap());
            super::line_patch(header, hunk, index, true).unwrap()
        };
        std::fs::write(root.join("notes.txt"), "a\nB\nc\nd\n").unwrap();
        // The hunk reads " a", "-b", "+B", " c", "+d". Discarding "+d" keeps the other change.
        super::discard_patch(&root, &line(4)).unwrap();
        assert_eq!(read(), "a\nB\nc\n");
        // Discarding "-b" brings b back beside B; discarding "+B" then leaves the file as it was.
        super::discard_patch(&root, &line(1)).unwrap();
        assert_eq!(read(), "a\nb\nB\nc\n");
        super::discard_patch(&root, &line(2)).unwrap();
        assert_eq!(read(), "a\nb\nc\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn tags_made_here_go_with_the_next_push_and_recent_branches_are_listed() {
        let _one = ONE_TRANSFER.lock().unwrap_or_else(|e| e.into_inner());
        let root = repository("tags-push", "a.txt", "a\n");
        let git = |args: &[&str]| super::git(&root, args).unwrap();
        let remote = std::env::temp_dir().join(format!("gitdesk-tags-remote-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&remote);
        let at = remote.to_str().unwrap().to_owned();
        super::git(&std::env::temp_dir(), &["init", "--quiet", "--bare", &at]).unwrap();
        git(&["remote", "add", "origin", &at]);
        let progress = super::Progress::default();
        super::push_current(&root, false, &progress).unwrap();
        // A tag made outside GitDesk is not pushed; one made here is, and then no longer waits.
        git(&["tag", "outside"]);
        super::create_tag(&root, "v1", "HEAD").unwrap();
        super::create_tag(&root, "dropped", "HEAD").unwrap();
        super::delete_tag(&root, "dropped").unwrap();
        assert_eq!(super::snapshot(&root).unwrap().unpushed_tags, ["v1"]);
        super::push_current(&root, false, &progress).unwrap();
        let tags = super::git(&remote, &["tag", "--list"]).unwrap();
        assert_eq!(tags.trim(), "v1");
        assert!(super::queued_tags(&root).is_empty());
        // Branches switched to most recently come first, without the current one.
        for args in [&["branch", "one"][..], &["branch", "two"], &["switch", "one"], &["switch", "two"], &["switch", "main"]] {
            git(args);
        }
        assert_eq!(super::snapshot(&root).unwrap().recent, ["two", "one"]);
        // A pull request from main would bring its one new commit into origin's main.
        std::fs::write(root.join("a.txt"), "a\nb\n").unwrap();
        git(&["commit", "--quiet", "-am", "More"]);
        git(&["fetch", "--quiet", "origin"]);
        let (base, commits, preview) = super::pull_request_preview(&root).unwrap();
        assert_eq!((base.as_str(), commits), ("origin/main", 1));
        assert!(preview.text.contains("+b"), "{}", preview.text);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&remote);
    }

    #[test]
    fn discarding_deletes_new_files_and_keeps_what_is_staged() {
        let root = repository("discard", "kept.txt", "first\n");
        std::fs::write(root.join("kept.txt"), "staged\n").unwrap();
        super::git(&root, &["add", "--", "kept.txt"]).unwrap();
        std::fs::write(root.join("kept.txt"), "edited\n").unwrap();
        std::fs::write(root.join("new.txt"), "new\n").unwrap();
        std::fs::write(root.join("other.txt"), "not chosen\n").unwrap();
        let change = |path: &str, index, work_tree| super::FileChange {
            path: path.into(),
            index,
            work_tree,
        };
        super::discard(&root, &[change("kept.txt", 'M', 'M'), change("new.txt", '?', '?')]).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("kept.txt")).unwrap(), "staged\n");
        assert!(!root.join("new.txt").exists());
        assert!(root.join("other.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn discarding_staged_files_goes_back_to_the_last_commit() {
        let root = repository("staged", "kept.txt", "first\n");
        let git = |args: &[&str]| super::git(&root, args);
        let change = |path: &str, index, work_tree| super::FileChange {
            path: path.into(),
            index,
            work_tree,
        };
        // A staged edit with a further unstaged one, and a file the commit would add.
        std::fs::write(root.join("kept.txt"), "staged\n").unwrap();
        std::fs::write(root.join("new.txt"), "new\n").unwrap();
        git(&["add", "--", "kept.txt", "new.txt"]).unwrap();
        std::fs::write(root.join("kept.txt"), "edited\n").unwrap();
        std::fs::write(root.join("other.txt"), "not chosen\n").unwrap();
        super::discard_staged(&root, &[change("kept.txt", 'M', 'M'), change("new.txt", 'A', ' ')])
            .unwrap();
        assert_eq!(std::fs::read_to_string(root.join("kept.txt")).unwrap(), "first\n");
        assert!(!root.join("new.txt").exists());
        assert_eq!(git(&["status", "--porcelain"]).unwrap(), "?? other.txt\n");
        // A staged deletion comes back.
        git(&["rm", "--quiet", "--", "kept.txt"]).unwrap();
        super::discard_staged(&root, &[change("kept.txt", 'D', ' ')]).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("kept.txt")).unwrap(), "first\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_file_with_a_path_past_260_characters_is_restored() {
        let root = repository("long", "kept.txt", "first
");
        let git = |args: &[&str]| super::git(&root, args).unwrap();
        let path = ["a", "b", "c", "d"].map(|part| part.repeat(60)).join("/") + "/file.txt";
        let blob = git(&["hash-object", "-w", "--", "kept.txt"]);
        let entry = format!("100644,{},{path}", blob.trim());
        git(&["update-index", "--add", "--cacheinfo", &entry]);
        git(&["commit", "--quiet", "-m", "Long"]);
        let file = super::FileChange {
            path: path.clone(),
            index: ' ',
            work_tree: 'D',
        };
        super::discard(&root, &[file]).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(&path)).unwrap(), "first
");
        assert_eq!(git(&["status", "--porcelain"]), "");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn taking_the_side_that_deleted_a_file_removes_it() {
        let root = repository("sides", "file.txt", "first\n");
        let git = |args: &[&str]| super::git(&root, args);
        git(&["switch", "--quiet", "-c", "removal"]).unwrap();
        git(&["rm", "--quiet", "--", "file.txt"]).unwrap();
        git(&["commit", "--quiet", "-m", "Remove"]).unwrap();
        git(&["switch", "--quiet", "main"]).unwrap();
        std::fs::write(root.join("file.txt"), "changed\n").unwrap();
        git(&["commit", "--quiet", "-am", "Change"]).unwrap();
        assert!(git(&["merge", "removal"]).is_err());
        // The current branch has a version, and taking it leaves the conflict to be marked.
        super::take_side(&root, "file.txt", false).unwrap();
        assert_eq!(std::fs::read_to_string(root.join("file.txt")).unwrap(), "changed\n");
        // The incoming branch deleted the file.
        super::take_side(&root, "file.txt", true).unwrap();
        assert!(!root.join("file.txt").exists());
        assert_eq!(git(&["status", "--porcelain"]).unwrap(), "D  file.txt\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn transfer_lines_give_text_and_percent() {
        let report = |text: &str, percent| {
            Some(Transfer {
                text: text.into(),
                percent,
            })
        };
        assert_eq!(
            transfer_line(b"Receiving objects:  45% (123/270), 1.20 MiB | 500.00 KiB/s"),
            report(
                "Receiving objects: 45% (123/270), 1.20 MiB | 500.00 KiB/s",
                Some(45)
            )
        );
        assert_eq!(
            transfer_line(b"remote: Compressing objects: 100% (2/2), done."),
            report("remote: Compressing objects: 100% (2/2), done.", Some(100))
        );
        assert_eq!(
            transfer_line(b" ! [rejected]        main -> main (fetch first)"),
            report("! [rejected] main -> main (fetch first)", None)
        );
        assert_eq!(transfer_line(b"  "), None);
    }

    #[test]
    fn ignore_patterns_are_anchored_and_match_literally() {
        assert_eq!(ignore_pattern("target/debug.log"), "/target/debug.log");
        assert_eq!(ignore_pattern("notes [v2]*.txt "), r"/notes \[v2\]\*.txt\ ");
    }

    #[test]
    fn filtering_preserves_original_indices_and_separate_index_worktree_rows() {
        let mut files = ChangedFiles::new(worktree_status(
            "MM src/Ä.rs\0UU conflict\0?? new\0D  deleted\0",
        ));
        assert_eq!((files.staged_count, files.conflict_count), (2, 1));
        assert_eq!(files.visible().len(), 5);
        assert!(files.filter("ä.RS"));
        assert_eq!(
            files.visible(),
            [
                FileRow {
                    index: 0,
                    staged: true
                },
                FileRow {
                    index: 0,
                    staged: false
                }
            ]
        );
        assert!(!files.filter("ä.RS"));
        assert!(files.filter("conflict"));
        assert_eq!(
            files.visible(),
            [FileRow {
                index: 1,
                staged: false
            }]
        );
        files.filter("missing");
        assert!(files.visible().is_empty());
        files.filter("");
        assert_eq!(
            files.visible().last(),
            Some(&FileRow {
                index: 3,
                staged: true
            })
        );
    }
}

#[cfg(all(test, target_os = "macos"))]
mod macos_path {
    use std::path::PathBuf;

    #[test]
    fn the_shell_path_comes_first_and_each_folder_once() {
        let then = ["/usr/bin", "/no/such/folder", "/bin", "relative"].map(PathBuf::from);
        let merged = super::merged_path(std::ffi::OsStr::new("/bin:/usr/bin:/bin"), &then);
        assert_eq!(merged, "/bin:/usr/bin");
    }
}
