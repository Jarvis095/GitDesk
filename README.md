# GitDesk 

A fast, native Git client for Windows, macOS and Linux, written in Rust with Zed’s GPUI. GitDesk keeps the GitHub Desktop habits you already know: review a change side by side, stage just the lines you want, commit, and push. It adds the tools GitHub Desktop leaves out.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/changes-light.png">
  <img src="docs/changes-dark.png" alt="GitDesk showing a numbered list of changed files beside a split diff of a Rust file, its code colored by syntax, with the commit summary below the list">
</picture>

- [GitDesk and GitHub Desktop](#gitdesk-and-github-desktop)
- [Install](#install)
- [Getting started](#getting-started)
- [Features](#features)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Updates](#updates)
- [Build from source](#build-from-source)
- [Contact](#contact)
- [License](#license)

## GitDesk and GitHub Desktop

GitHub Desktop is a mature, widely used app, and GitDesk follows its layout on purpose. This is how the two compare, checked against GitHub Desktop’s documentation, release notes and issue tracker in December 2026, when 3.7.2 is the newest release. The speed and memory figures below were measured on 3.7.1.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/comparison-light.svg">
  <img src="docs/comparison-dark.svg" alt="GitDesk compared with GitHub Desktop. GitDesk opens a repository 1.6 times faster, switches to History 7 times faster and idles in 7.5 times less memory. Only GitDesk has Linux builds, many stashes, stashing chosen files, leak guard, push preview, X-Ray, search by changed lines, blame, bisect, a branch graph, line counts and Sigstore attestations. Both have diffs, syntax colors, spellcheck, cherry-pick and squash, worktrees, pull request checks, AI commit messages and GitHub links. GitHub Desktop is ahead with signed installers, multiple accounts and a longer track record.">
</picture>

### Speed and memory

Both apps were measured on the same Windows 11 PC, in a clone of [ComfyUI](https://github.com/Comfy-Org/ComfyUI) with 6,178 commits and 1,303 files. Each time is the median of six launches that followed a warm-up launch.

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/speed-light.svg">
  <img src="docs/speed-dark.svg" alt="Bar chart comparing GitDesk 1.2.0 with GitHub Desktop 3.7.1 on Windows 11. Opening a repository: GitDesk 350 ms, GitHub Desktop 570 ms. Switching to History: GitDesk 40 ms, GitHub Desktop 280 ms. Memory once idle: GitDesk 19 MB, GitHub Desktop 142 MB.">
</picture>

| | GitDesk 1.2.0 | GitHub Desktop 3.7.1 |
| --- | --- | --- |
| Window on screen after launch | 280 ms | 450 ms |
| Changes on screen after launch | 350 ms | 570 ms |
| Newest commit on screen after clicking **History** | 40 ms | 280 ms |
| Memory 20 seconds after launch | 19 MB in 1 process | 142 MB in 4 processes |

How they were measured:

- GitDesk was started with `gitdesk <folder>`. GitHub Desktop, which reopens the repository it had open last, was started on its own. Both were signed in to GitHub.
- The window time is when Windows first reports a visible window for the app. The other times come from Windows UI Automation, which checks again and again for text the view shows, such as **No local changes**, so each can be a few tens of milliseconds late. **History** was clicked three seconds after the changes appeared.
- Memory is the private working set of the app and every process it started, as Task Manager shows it, with GitDesk’s own repository open. It is the median of three launches.
- In GitDesk’s own repository, with 25 commits, the launch times came within 25 ms of these.

Your times will differ with your computer and repository.

### Where GitDesk goes further

| | GitDesk | GitHub Desktop |
| --- | --- | --- |
| How it is built | Native Rust app drawn on the GPU by GPUI | Electron app that bundles Chromium |
| Platforms | Windows, macOS and Linux, each for x86-64 and ARM64 | Windows and macOS; no official Linux release |
| Stashes | Any number of stashes, each listed, applied or dropped on its own | One set of stashed changes at a time |
| History | Optional branch graph beside the commit list | Commit list only |
| Changed files | Numbered rows with added and removed line counts for every file | File names only |
| Blame | **Show blame** lists the date, commit and author of every line of a file | Not available |
| Bisect | A guided search for the commit that broke something, answered with **Works here** and **Broken here** | Not available |
| Leak guard | Warns before you commit, and before you push, when an added line looks like a key or password | Not available; only GitHub’s push protection, after you push |
| Push preview | **Push** first lists the commits and files that will go, and any secrets among them | Pushes at once |
| X-Ray | One page for commits on no branch (with **Restore…**), the heaviest tracked files, stale branches and worktrees whose folder is gone | Not available |
| History search | **Search changed lines** finds the commits that added or removed a piece of text | No commit search in History; it is an open request |
| Stash | **Stash this change…** stashes only the files you pick | Stashes every change at once |
| Blame | **Show blame, skipping formatting** steps over commits you marked as formatting-only | Not available |
| Release integrity | Installers and checksums signed with Sigstore attestations, checked by the built-in updater | Code-signed installers |

GitDesk also uses the same Git credentials as fetch, pull and push for its GitHub sign-in, so there is one account to manage, and the GitHub CLI is not required.

### Where GitHub Desktop is ahead

| | GitHub Desktop | GitDesk |
| --- | --- | --- |
| Installers | Code-signed and notarized | Not code-signed yet, so Windows and macOS warn the first time you open them |
| Accounts | Personal and work accounts signed in at once, including several on one GitHub Enterprise server (3.7) | One GitHub sign-in at a time |
| Track record | Years of releases and a large user base | A young project; 1.0 came out in November 2026 |

Both apps offer:

- Split and unified diffs that can widen to the whole file, staging and discarding of single lines, amend, co-authors, and a list of what changed inside a submodule.
- Syntax colors in diffs for more than 30 languages, for keywords, types, function names and operators as well as comments, strings and numbers, with a comment or string that spans several lines colored throughout, and side-by-side, swipe, onion-skin and difference views of a changed image.
- Spellcheck of the commit message on every system each app runs on, with unknown words underlined where you type them and fixes in the right-click menu.
- New repositories that start with any `.gitignore` template and license GitHub offers, and a first commit made for you.
- Undo, revert, cherry-pick, reset to a commit, and tags you can create, push with your next push, and delete.
- Commits you drag to reorder them, onto one another to squash them, or onto a branch to cherry-pick them there. Shift selects commits in a row, shown as one diff; Ctrl picks any commits to cherry-pick or squash together.
- Emoji, `@mention` and `#issue` suggestions while you write a commit message.
- Worktrees you can create, open, rename and delete, a choice between bringing uncommitted work to another branch and leaving it behind, and a warning before a merge that will conflict.
- A warning before you commit to a branch GitHub protects, a commit that breaks the repository’s rulesets stopped before it is made, a fetch in the background, an offer to fork a repository you cannot push to, a preview of a pull request before you open it, recently used branches at the top of the branch list, pull request lists with checks, desktop notifications for failed checks and pull request reviews, and GitHub Enterprise repositories.
- github.com’s **Open with GitHub Desktop** links and a command that opens a folder from a terminal, both reaching the window that is already open, and updates that install themselves on Windows and macOS.
- An AI model that writes a commit message or suggests how to resolve a conflict: GitHub Desktop through Copilot, GitDesk through Claude with your own Anthropic API key.

## Install

Download the installer matching your operating system and processor from the [latest release](https://github.com/Jarvis095/GitDesk/releases/latest). Install [Git](https://git-scm.com/downloads) so GitDesk can work with your repositories.

| Platform | Installer | Where to open GitDesk |
| --- | --- | --- |
| Windows | Run the `.exe` setup for x86-64 or ARM64. Select the desktop shortcut if you want one. | Search **GitDesk** in Start. Right-click it to pin it to Start or the taskbar. |
| macOS | Open the `.pkg` for Apple silicon (ARM64) or Intel (x86-64) and follow Installer. | Open **GitDesk** in Applications or Spotlight. To pin it, use **Options → Keep in Dock** on its Dock icon. |
| Linux | Open the `.deb` (Debian/Ubuntu), `.rpm` (Fedora), or `.pkg.tar.zst` (Arch Linux) in your package installer. Choose x86-64 or ARM64 to match your machine. | Find **GitDesk** in the applications menu. GNOME and KDE offer pinning from the launcher. |

On macOS, the installer is not notarized yet, so macOS stops it the first time. Open **System Settings → Privacy & Security** and choose **Open Anyway** beside the message about GitDesk, then open the installer again. The installer also adds the `gitdesk` command to `/usr/local/bin`.

Linux packages can also be installed from the download directory with `sudo apt install ./gitdesk-linux-x86_64.deb`, `sudo dnf install ./gitdesk-linux-x86_64.rpm`, or `sudo pacman -U ./gitdesk-linux-x86_64.pkg.tar.zst`. On ARM64, use the file with `arm64` in its name. Linux packages target glibc 2.39 or newer.

### Verify your download

GitDesk’s GitHub Actions workflow signs the installers and checksum file with Sigstore. Run the following command with the GitHub CLI, substituting the filename you downloaded.

```sh
gh attestation verify gitdesk-windows-x86_64-setup.exe --repo Jarvis095/GitDesk
```

Each release also includes `SHA256SUMS.txt` and the signature bundle, `gitdesk.sigstore.json`. Windows may show **Unknown publisher** because setup has no Authenticode publisher certificate. The macOS application is ad-hoc signed, and its installer is unnotarized.

## Getting started

### Sign in to GitHub

The first time GitDesk opens, it asks you to sign in to GitHub. The account lists your pull requests, their checks and your repositories, and publishes new repositories.

- **Sign in with your browser** asks Git’s credential manager to sign you in. Git for Windows includes Git Credential Manager, which opens GitHub’s sign-in page. If you are already signed in for `git push`, GitDesk uses that sign-in without asking. On macOS, Git keeps its sign-ins in the keychain, which cannot open GitHub’s sign-in page by itself. Install Git Credential Manager with `brew install --cask git-credential-manager`, or sign in to the GitHub CLI with `gh auth login`. GitDesk uses either one.
- **Use a token…** accepts a [personal access token](https://github.com/settings/tokens) with the `repo` scope. Use it where no credential manager can open a browser. GitDesk checks the token with GitHub and hands it to Git’s credential helper.
- **Skip for now** opens GitDesk without an account. Local repositories and other Git hosts work without signing in. Sign in later from **Settings → Accounts**.

GitDesk stores no password or token of its own. The sign-in lives in Git’s credential manager, shared with fetch, pull and push. If the GitHub CLI is already signed in, GitDesk uses that sign-in too. **Settings → Accounts → Sign out** removes the saved GitHub credential from Git.

### Make your first commit

1. Choose **Open a folder** and select a Git working tree, or choose **Clone repository** to clone from your GitHub account, a GitHub Enterprise host, or any URL.
2. Open **Changes**. Select a file to see its diff. Check its box to stage it, or select lines in a tracked text file to stage a smaller change.
3. Enter a commit summary and choose **Commit** to the current branch. The icon rail on the left switches between Repositories, Changes, History, Branches, Pull requests and Settings. Use **Push** in the top bar when you’re ready.

## Features

### Changes and commits

- Switch between split and unified diffs, and ignore whitespace changes. **Show whole file** shows every line of the file around its changes. A changed submodule lists the commits it gained and lost. Partially staged files have separate staged and working-tree rows.
- Diffs color the comments, strings, numbers, keywords, types, function names and operators of more than 30 programming languages. A comment or string that spans several lines is colored throughout, even when the change is far below where it began. A changed image shows its before and after versions side by side, or in one frame: **Swipe** wipes the new version over the old, **Onion skin** fades it in, and **Difference** shows black where the two agree and brighter colors the more they differ.

  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/image-light.png">
    <img src="docs/image-dark.png" alt="GitDesk showing a changed image: the old version and the new one next to each other, each with its size">
  </picture>

- Every changed file shows how many lines it adds and removes, and the list totals what is staged.
- Stage or discard a single hunk, or select individual lines to stage. Right-click a changed line and choose **Discard this line** to undo just that line in the file.
- Select several changed files to act on them together. <kbd>Ctrl</kbd>-click (<kbd>Cmd</kbd>-click on macOS) adds or removes one file, and <kbd>Shift</kbd>-click selects every file from the open one to the one you click. A selected file’s checkbox, **Include**, **Exclude**, and **Discard** then apply to the whole selection.
- Right-click a changed file, or choose **File actions**, to include or exclude it, discard its changes, add it to `.gitignore`, copy its path, or open it.
- Amend the last commit and add a co-author from **More options**.
- Type `:`, `@` or `#` in the commit summary or description, and GitDesk suggests GitHub’s emoji, the repository’s contributors, or its issues and pull requests. Click a suggestion to put it in. Suggestions need a GitHub sign-in and a github.com repository.
- Words the spell checker does not know are underlined in the commit summary and description. Right-click one for up to three fixes, or click the fix listed under the fields. GitDesk uses the system’s checker on Windows and macOS, and Hunspell or Aspell on Linux when one is installed. Code in backticks, paths, mentions and CamelCase names are left alone.
- **Leak guard**: when a staged line looks like an AWS, GitHub, Anthropic, Stripe, Slack or Google key, a private key, or a `password = …` style assignment, GitDesk says so above **Commit** and asks before it commits. Values are masked, and only added lines are scanned.
- Right-click a changed file and choose **Stash this change…** to stash just that file, or the selected files, new ones included. The rest of the working tree stays as it is.
- **Show blame**, in **File actions**, lists the date, commit and author of every line of a file. **Show blame, skipping formatting** steps over commits you marked with **Mark as formatting commit** in History, which adds them to the repository’s `.git-blame-ignore-revs`.

  <picture>
    <source media="(prefers-color-scheme: light)" srcset="docs/blame-light.png">
    <img src="docs/blame-dark.png" alt="GitDesk blame view: each line of a file with its date, commit and author">
  </picture>

- GitDesk backs up your tracked files before every discard. **Restore last discarded changes**, in **Repository actions**, brings the latest backup back. New files that Git was not tracking yet are not in the backup.
- Resolve merge conflicts with both sides shown next to each other, then mark the file resolved and continue or abort the merge.
- GitDesk reloads the changed files when you return to its window.

### History and branches

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/history-light.png">
  <img src="docs/history-dark.png" alt="GitDesk History page: the commit list with pushed and unpushed commits, the branch path above the selected commit, and its diff with the two versions side by side">
</picture>

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/branches-light.png">
  <img src="docs/branches-dark.png" alt="GitDesk Branches page: local and remote branches, two worktrees and two stashes in one list">
</picture>

- Browse commit history with an optional branch graph, and inspect each commit’s files and diff in a split or unified view.
- Create a branch or tag from any commit, delete a tag, revert a commit, or undo the latest one. A tag you create goes to the remote with your next push, and **Push** counts it when it is all there is to send. Tags made outside GitDesk stay local.
- **Search changed lines**, beside the filter in History, lists the commits that added or removed the text you type.
- **X-Ray** (<kbd>Ctrl</kbd>+<kbd>3</kbd>) scans the repository for what Git hides: possible secrets in your changes, commits the reflog remembers but no branch keeps (**Restore…** puts one on a new branch), the heaviest tracked files, worktrees whose folder is gone (**Prune**), and local branches with no commit in three months (**Delete**; the tip stays in X-Ray’s lost commits). **Rescan** runs it again.
- **Push** shows what will be sent first: the commits, the changed files, and any possible secrets in the added lines, which turn the button into **Push anyway**.
- **Recent branches**, at the top of Branches, lists the five branches you switched to last.
- Reorder or squash commits that are not pushed yet by dragging them. Drop a commit on another to squash it into that one, or on the top or bottom edge of another to move it there. **Move up**, **Move down** and **Squash into previous commit** in **Commit actions** do the same from the keyboard. Uncommitted work is kept, staged as it was. If Git cannot replay the commits in the new order, nothing changes.
- With a GitHub sign-in, History shows each author’s GitHub picture beside the newest hundred pushed commits of a github.com repository.
- Hold Shift and click a second commit to select every commit between the two, or use **Also select previous commit** in **Commit actions**. GitDesk shows them as one change and can squash them into one commit.
- <kbd>Ctrl</kbd>-click (<kbd>Cmd</kbd>-click on macOS) adds a commit to the selection or takes it out. Commits that do not follow one another can be squashed or cherry-picked together, but have no single diff to show.
- **Cherry-pick onto** a branch in **Commit actions** switches to that branch and repeats the selected commits there. While you drag commits, the other local branches appear at the foot of the list: drop the commits on one to do the same. Uncommitted work stays on the branch you left, as a stash.
- After a merge, cherry-pick, rebase, squash or move, **Undo** in the status bar puts the branch back where it was and keeps your uncommitted work.
- Find the commit that broke something with **Find what broke (bisect)** in **Commit actions**. Start from a commit that is broken, click the last commit that worked, then answer **Works here** or **Broken here** for each commit GitDesk checks out until it names the culprit. Commit or stash your changes first.
- Create, rename, merge, squash and merge, rebase and delete branches, including remote branches. Before a merge, GitDesk says which files will conflict.
- Switching branches with uncommitted work asks whether to bring it along or leave it on the old branch as a stash.
- Save, apply and drop stashes, and create, open, rename and delete worktrees, from **Branches**.
- **Force push** appears only after a rebase or amend leaves your branch diverged from its upstream.

### GitHub

- See open pull requests for the repository, check one out, and open it on GitHub. Pull requests from forks are checked out too.
- **Create pull request** (<kbd>Ctrl</kbd>+<kbd>R</kbd>), or **Preview pull request** on the current branch in Branches, shows everything the branch would bring into the repository’s default branch, as one diff with the number of commits. **Create pull request** there opens GitHub’s form.
- See each pull request’s checks, with passed, failed and other results counted, and re-run failed workflow jobs.
- Publish a local repository to your GitHub account as a private repository.
- When GitHub protects the branch you are on, so that a push straight to it may be refused, GitDesk says so above **Commit** and offers **New branch**. It also warns when commits to the branch must be signed and Git is not set to sign them. When the repository’s rulesets ask for a commit message or email of a certain form, **Commit** stays off and the rule is shown until the commit follows it. Rulesets your account may bypass are left out.
- Open the repository, a branch, a commit or a new issue on GitHub.
- GitDesk tells you when checks fail on one of your open pull requests, and when someone approves, comments on or asks for changes to one. It looks every two minutes at the github.com repository it has open. While GitDesk is in front, the news goes to the status bar; otherwise it comes as a desktop notification. Turn this off in **Settings → Integrations**. On macOS the notification names Script Editor as its sender, and on Linux it needs `notify-send`.
- github.com’s **Open with GitHub Desktop** buttons open GitDesk. A link to a repository in your list opens it, then fetches and switches to the linked branch or selects the linked pull request. A link to any other repository fills in the clone form. GitHub Desktop takes these links back each time it starts, and GitDesk takes them again each time it starts. Turn off **GitHub links** in **Settings → Integrations** to hand them back to the app that had them before.
- GitHub Enterprise repositories are listed through the [GitHub CLI](https://cli.github.com/). Run `gh auth login --hostname <your host>` to connect one.

### Claude

GitDesk can ask Claude for help once you add an Anthropic API key in **Settings → Integrations**. Without a key, nothing is sent and the two buttons below are hidden.

- **Write with Claude**, under the commit fields, drafts the summary and description from the staged changes.
- **Resolve with Claude**, on a conflicted file, suggests a resolution, explains it, and asks before it rewrites the file. You still mark the file resolved yourself.
- The staged changes with the subjects of the last ten commits, or the conflicted file, go to Anthropic only when you choose one of these. Requests go to Claude Opus 5.5 and are billed to the key’s account; if that model declines one, Anthropic may answer it with another Claude model. The key is kept in Git’s credential helper, like the GitHub sign-in.

### Workspace

- Fetch, pull, push and clone show Git’s progress in the status bar while they run. GitDesk also fetches every ten minutes while nothing else is running, without asking for a password.
- When GitHub refuses a push because your account cannot write to the repository, GitDesk offers to fork it: the fork becomes `origin`, the original stays as `upstream`, and your branch is pushed to the fork.
- Drop a folder on the window to open it, or run `gitdesk <folder>` in a terminal; `gitdesk` alone opens the folder you are in on macOS. `gitdesk https://github.com/<owner>/<repository>` opens that repository as a link would. A link or command reaches the GitDesk window that is already open instead of starting a second one. The Windows installer puts `gitdesk` on your PATH (open a new terminal after installing), the macOS package puts it in `/usr/local/bin`, and the Linux packages in `/usr/bin`.
- **Create new** can start a repository with a README, any of GitHub’s `.gitignore` templates and any license GitHub offers, filled in with the year and your Git name. Choose **Make the first commit** to commit them, or leave them in Changes to read first. The lists come from GitHub and need a connection, not a sign-in.
- GitDesk finds the code editors installed on your computer, including Visual Studio Code, Cursor, Windsurf, Zed, Sublime Text, Visual Studio, Xcode, Android Studio and the JetBrains IDEs. Each one gets an **Open in** entry in the file menu and in **Repository actions**. If yours is not listed, choose it in **Settings → Integrations**, where you also pick the editor the **Open in editor** shortcut uses.
- **Repository actions** opens the repository in a terminal or in your file manager.
- Choose **Light**, **Dark**, or **System Default** in **Settings → Appearance**.
- Screen readers on Windows can name and operate GitDesk’s buttons, tabs, checkboxes and text fields.

## Keyboard shortcuts

Use <kbd>Cmd</kbd> in place of <kbd>Ctrl</kbd> on macOS.

| Shortcut | Action |
| --- | --- |
| <kbd>Ctrl</kbd>+<kbd>1</kbd> / <kbd>Ctrl</kbd>+<kbd>2</kbd> / <kbd>Ctrl</kbd>+<kbd>3</kbd> | Changes / History / X-Ray |
| <kbd>Ctrl</kbd>+<kbd>T</kbd> / <kbd>Ctrl</kbd>+<kbd>B</kbd> | Repositories / Branches |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>N</kbd> | New branch |
| <kbd>Ctrl</kbd>+<kbd>P</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>P</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>T</kbd> | Push / Pull / Fetch |
| <kbd>Ctrl</kbd>+<kbd>R</kbd> | Create pull request |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>A</kbd> / <kbd>Ctrl</kbd>+<kbd>`</kbd> | Open in editor / terminal |
| <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>G</kbd> | Show in file manager / View on GitHub |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Settings |

On macOS, <kbd>Cmd</kbd>+<kbd>W</kbd> and the window’s close button hide GitDesk and keep it running, and its Dock icon brings the window back. <kbd>Cmd</kbd>+<kbd>Q</kbd> quits, <kbd>Cmd</kbd>+<kbd>M</kbd> minimizes, and <kbd>Cmd</kbd>+<kbd>H</kbd> hides GitDesk.

GitDesk opened from Finder or the Dock uses the programs your login shell finds, such as Homebrew’s Git, Git LFS, the GitHub CLI and Git hooks’ tools.

## Updates

GitDesk checks GitHub Releases with `curl` when it starts. When a newer release exists, the **Settings** button at the foot of the icon rail is named **Settings • Update**.

On Windows and macOS, open **Settings → Updates** and choose **Download and install**. GitDesk downloads the installer, checks it against the release’s `SHA256SUMS.txt`, installs it, and reopens. macOS asks for an administrator’s password first, since the app lives in Applications. When the GitHub CLI is signed in, GitDesk also verifies the installer’s Sigstore signature and refuses an installer that fails. Without a signed-in GitHub CLI, the checksum is the only check, so the download is trusted as far as GitHub’s release page is.

On Linux, **Open download page** takes you to the release so you can install its package as described in [Install](#install).

## Build from source

Install stable Rust and Git. On Windows, install Visual Studio C++ Build Tools and the Windows SDK, including `fxc.exe`. Set `GPUI_FXC_PATH` to its full path if GPUI cannot locate it. On macOS, install Xcode with its Metal toolchain. The [desktop build workflow](.github/workflows/build.yml) lists the Linux development packages and builds each target.

```sh
git clone https://github.com/Jarvis095/GitDesk.git
cd GitDesk
cargo run --locked --release
```

Pass a repository path to open it directly with `cargo run --locked --release -- /path/to/repository`. Run the test suite with `cargo test --locked`.

`python3 packaging/package.py <target>` builds the installers for the system it runs on. It signs them when a certificate is configured; the variables it reads are listed at the top of [packaging/package.py](packaging/package.py).

## Contact

Questions, ideas and bug reports are welcome on Discord: **stark.jarvis**. You can also [open an issue](https://github.com/Jarvis095/GitDesk/issues).

## License

GitDesk is available under the [MIT License](LICENSE). The bundled Archivo and Spline Sans Mono fonts use the SIL Open Font License; each licence is in [assets/fonts](assets/fonts). The rail icons are from [Lucide](https://lucide.dev) under the ISC License.
