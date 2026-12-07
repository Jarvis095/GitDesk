# Graph Report - GitDesk  (2026-12-07)

## Corpus Check
- 38 files · ~77,296 words
- Verdict: corpus is large enough that graph structure adds value.
- Unclassified: 12 file(s) not represented in the graph (top: .ttf 6, (none) 2, .ico 1)

## Summary
- 1252 nodes · 3356 edges · 61 communities (46 shown, 15 thin omitted)
- Extraction: 89% EXTRACTED · 11% INFERRED · 0% AMBIGUOUS · INFERRED: 377 edges (avg confidence: 0.77)
- Token cost: 0 input · 0 output

## Graph Freshness
- Built from commit: `b913e477`
- Run `git rev-parse HEAD` and compare to check if the graph is stale.
- Run `graphify update .` after code changes (no API cost).

## Community Hubs (Navigation)
- GitDesk
- github.rs
- syntax.rs
- accessibility.rs
- mod.rs
- links.rs
- git.rs
- instance.rs
- main.rs
- .changes
- update.rs
- Result
- px
- assistant.rs
- Button
- .lines
- adapter.rs
- nfpm.yml
- compose.rs
- git
- .history
- .action
- transfer
- steps
- package.py
- .render
- GitDesk
- Form
- preview
- .branches
- build
- Input
- Secret
- .rewrite
- icons.rs
- Ring
- build.yml
- sign
- .render
- Page
- GitDesk — Design
- text_scale
- branch_path.rs
- Features
- Glyph
- SettingsTab
- Meter
- ImageView
- OneLine
- CloneSource
- Landing
- GitDesk
- Account
- Confirm
- difference
- AGENTS.md
- CLAUDE.md
- .claude/CLAUDE.md
- gitdesk

## God Nodes (most connected - your core abstractions)
1. `GitDesk` - 141 edges
2. `git()` - 65 edges
3. `Result` - 61 edges
4. `px()` - 55 edges
5. `Button` - 37 edges
6. `row()` - 33 edges
7. `Language` - 31 edges
8. `Snapshot` - 29 edges
9. `Session` - 28 edges
10. `readable()` - 26 edges

## Surprising Connections (you probably didn't know these)
- `GitDesk` --references--> `Starter`  [INFERRED]
  src/main.rs → src/git.rs
- `Bridge` --references--> `Adapter`  [INFERRED]
  src/accessibility.rs → src/accessibility/adapter.rs
- `Bridge` --references--> `Latest`  [INFERRED]
  src/accessibility.rs → src/accessibility/adapter.rs
- `install()` --references--> `GitDesk`  [INFERRED]
  src/accessibility.rs → src/main.rs
- `Input` --references--> `InputState`  [INFERRED]
  src/controls.rs → src/accessibility.rs

## Import Cycles
- 1-file cycle: `src/git.rs -> src/git.rs`
- 1-file cycle: `src/branch_path.rs -> src/branch_path.rs`
- 1-file cycle: `src/views/mod.rs -> src/views/mod.rs`
- 1-file cycle: `src/editors.rs -> src/editors.rs`
- 1-file cycle: `src/update.rs -> src/update.rs`
- 1-file cycle: `src/syntax.rs -> src/syntax.rs`

## Communities (61 total, 15 thin omitted)

### Community 0 - "GitDesk"
Cohesion: 0.06
Nodes (21): fetch_quietly(), snapshot(), WorkingCopy, Link, SignedIn, Appearance, Dark, Light (+13 more)

### Community 1 - "github.rs"
Cohesion: 0.06
Nodes (66): load(), a_branch_is_read_from_its_rules(), API, avatars(), branch_rules(), BranchRules, check_lines(), checks() (+58 more)

### Community 2 - "syntax.rs"
Cohesion: 0.05
Nodes (61): hunk_numbers(), hunk_starts(), line_patch(), a_comment_or_string_carries_on_to_the_lines_after_it(), ASSEMBLY, basic(), C, closing() (+53 more)

### Community 3 - "accessibility.rs"
Cohesion: 0.06
Nodes (19): Bridge, button(), Control, Field, frame(), Handler, input(), InputState (+11 more)

### Community 4 - "mod.rs"
Cohesion: 0.07
Nodes (29): checkbox(), clear_style(), CODE_ROW, CODE_SIZE, diff_colors(), diff_row(), diff_row_pair(), DISPLAY (+21 more)

### Community 5 - "links.rs"
Cohesion: 0.09
Nodes (33): reads_the_repository_from_github_remotes_only(), slug(), after(), applications(), catch(), caught(), CFRelease(), CFStringCreateWithBytes() (+25 more)

### Community 6 - "git.rs"
Cohesion: 0.06
Nodes (29): a_finished_bisect_names_the_culprit(), a_folder_that_is_gone_is_named_in_plain_words(), blame(), blame_date(), blame_names_the_day_and_author_of_every_line(), COUNTED_FILES, EMPTY_TREE, exact_limits_are_complete_and_partial_lines_are_never_returned() (+21 more)

### Community 7 - "instance.rs"
Cohesion: 0.08
Nodes (24): detect(), Editor, install_patterns_match_plain_paths_and_the_newest_versioned_folder(), installed(), Known, KNOWN, list(), jetbrains! (+16 more)

### Community 8 - "main.rs"
Cohesion: 0.06
Nodes (22): ADDED, ADDED_ROW, APP_ID, BACKGROUND_FETCH, BASE_TEXT, BranchCheck, FUNCTION, KEYWORD (+14 more)

### Community 9 - ".changes"
Cohesion: 0.18
Nodes (5): FixSpelling, GitDesk, row(), scaled(), segmented()

### Community 10 - "update.rs"
Cohesion: 0.10
Nodes (30): process(), run(), check(), checksum(), checksum_matches_the_exact_asset_name(), CHECKSUMS, curl(), CURRENT (+22 more)

### Community 11 - "Result"
Cohesion: 0.11
Nodes (30): a_backup_ref_is_not_created_when_there_is_nothing_to_save(), account_details(), AccountDetails, apply_patch(), apply_rewrite(), backup(), Carry, Bring (+22 more)

### Community 12 - "px"
Cohesion: 0.18
Nodes (16): readable(), action_group(), caption(), column(), empty(), heading(), px(), rule() (+8 more)

### Community 13 - "assistant.rs"
Cohesion: 0.12
Nodes (29): answer(), ask(), commit_message(), config(), each_conflict_is_replaced_by_its_resolution(), FALLBACK, forget_key(), HOST (+21 more)

### Community 14 - "Button"
Cohesion: 0.10
Nodes (3): Button, Click, KeyboardFocus

### Community 15 - ".lines"
Cohesion: 0.12
Nodes (19): ChangedFiles, display_remote(), FileChange, FileRow, filtering_preserves_original_indices_and_separate_index_worktree_rows(), joined(), line_counts(), LineCount (+11 more)

### Community 16 - "adapter.rs"
Cohesion: 0.12
Nodes (6): Actions, Actions<F>, Adapter, Deactivated, Latest, Platform

### Community 17 - "nfpm.yml"
Cohesion: 0.08
Nodes (24): arch, depends, contents, dst, file_info, src, depends, recommends (+16 more)

### Community 18 - "compose.rs"
Cohesion: 0.12
Nodes (15): APOSTROPHES, check(), Helpers, ispell(), misspelled(), Misspelling, only_prose_is_spell_checked(), prose() (+7 more)

### Community 19 - "git"
Cohesion: 0.12
Nodes (23): a_changed_submodule_lists_its_new_commits(), a_commit_reset_away_is_lost_and_can_be_restored(), a_file_with_a_path_past_260_characters_is_restored(), a_hunk_inside_a_comment_starts_inside_it(), a_merge_is_previewed_and_can_be_undone_with_work_in_the_tree(), a_refused_push_goes_to_a_fork_and_keeps_the_original_as_upstream(), both_sides_of_a_changed_picture_are_read(), commits_are_squashed_and_moved_and_a_failure_changes_nothing() (+15 more)

### Community 20 - ".history"
Cohesion: 0.17
Nodes (14): strip(), Commit, ignore(), Snapshot, GitDesk, entry(), file_menu(), grow_entry() (+6 more)

### Community 22 - "transfer"
Cohesion: 0.15
Nodes (18): cancel(), clear(), create_tag(), delete_tag(), latest(), Progress, push_current(), push_to_fork() (+10 more)

### Community 23 - "steps"
Cohesion: 0.13
Nodes (18): steps, BUNDLE, steps, env, id, if, name, run (+10 more)

### Community 24 - "package.py"
Cohesion: 0.23
Nodes (7): linux(), macos(), main(), run(), sign_windows(), windows(), write_notices()

### Community 25 - ".render"
Cohesion: 0.18
Nodes (4): DraggedCommits, GitDesk, modal_layer(), step_focus()

### Community 26 - "GitDesk"
Cohesion: 0.13
Nodes (15): Build from source, Contact, Getting started, GitDesk, GitDesk and GitHub Desktop, Install, Keyboard shortcuts, License (+7 more)

### Community 27 - "Form"
Cohesion: 0.13
Nodes (13): Form, ClaudeKey, Clone, Identity, NewBranch, NewRepository, NewTag, NewWorktree (+5 more)

### Community 28 - "preview"
Cohesion: 0.19
Nodes (11): a_diff_can_show_the_whole_file(), blobs(), diff(), git_loose(), git_process(), image_sides(), is_image(), merge_conflicts() (+3 more)

### Community 29 - ".branches"
Cohesion: 0.18
Nodes (9): GitDesk, folder_name(), RefLine, Branch, Heading, Stash, Worktree, stop() (+1 more)

### Community 30 - "build"
Cohesion: 0.15
Nodes (13): env, name, runs-on, strategy, CARGO_INCREMENTAL, TARGET, runner, target (+5 more)

### Community 32 - "Secret"
Cohesion: 0.29
Nodes (12): a_push_dossier_lists_what_never_was_pushed(), Dossier, masked(), only_added_lines_are_scanned_for_secrets(), push_dossier(), scan_diff(), scan_line(), Secret (+4 more)

### Community 33 - ".rewrite"
Cohesion: 0.29
Nodes (7): arrange(), only_the_branch_s_own_commits_can_be_squashed_or_moved(), Plan, Rewrite, Earlier, Later, Squash

### Community 34 - "icons.rs"
Cohesion: 0.29
Nodes (3): glyph(), rail_icon(), search()

### Community 36 - "build.yml"
Cohesion: 0.20
Nodes (8): name, on, pull_request, push, workflow_dispatch, permissions, contents, branches

### Community 37 - "sign"
Cohesion: 0.20
Nodes (10): sign, actions, artifact-metadata, attestations, id-token, if, name, needs (+2 more)

### Community 40 - "Page"
Cohesion: 0.22
Nodes (8): Page, Branches, Changes, History, PullRequests, Repositories, Settings, Xray

### Community 41 - "GitDesk — Design"
Cohesion: 0.25
Nodes (7): Components, GitDesk — Design, Palette, Product truth, Shape and depth, Type, World: Quarry

### Community 42 - "text_scale"
Cohesion: 0.29
Nodes (3): EmbeddedAssets, system_text_scale(), text_scale()

### Community 44 - "Features"
Cohesion: 0.33
Nodes (6): Changes and commits, Claude, Features, GitHub, History and branches, Workspace

### Community 45 - "Glyph"
Cohesion: 0.33
Nodes (6): Glyph, Check, Chevron, Fetch, Pull, Push

### Community 46 - "SettingsTab"
Cohesion: 0.33
Nodes (6): SettingsTab, Accounts, Appearance, Git, Integrations, Updates

### Community 47 - "Meter"
Cohesion: 0.40
Nodes (4): Meter, .EASE, .FRAME, .TRAVEL

### Community 48 - "ImageView"
Cohesion: 0.40
Nodes (5): ImageView, Difference, Onion, Sides, Swipe

### Community 50 - "CloneSource"
Cohesion: 0.50
Nodes (4): CloneSource, Enterprise, GitHub, Url

### Community 51 - "Landing"
Cohesion: 0.50
Nodes (4): Landing, Above, Below, Into

### Community 53 - "Account"
Cohesion: 0.67
Nodes (3): Account, Checking, SignedOut

## Knowledge Gaps
- **76 isolated node(s):** `gitdesk`, `Frame`, `T`, `Squash`, `Earlier` (+71 more)
  These have ≤1 connection - possible missing edges or undocumented components. (Counts symbols only; 372 node(s) total have ≤1 connection when file, concept and rationale nodes are included.)
- **15 thin communities (<3 nodes) omitted from report** — run `graphify query` to explore isolated nodes.

## Suggested Questions
_Questions this graph is uniquely positioned to answer:_

- **Why does `GitDesk` connect `GitDesk` to `github.rs`, `accessibility.rs`, `mod.rs`, `links.rs`, `git.rs`, `instance.rs`, `main.rs`, `update.rs`, `Result`, `.lines`, `compose.rs`, `.history`, `transfer`, `.render`, `Form`, `Secret`, `Page`, `SettingsTab`, `Meter`, `ImageView`, `CloneSource`, `Account`, `Confirm`?**
  _High betweenness centrality (0.182) - this node is a cross-community bridge._
- **Are the 16 inferred relationships involving `GitDesk` (e.g. with `install()` and `Helpers`) actually correct?**
  _`GitDesk` has 16 INFERRED edges - model-reasoned connections that need verification._
- **What connects `gitdesk`, `Frame`, `T` to the rest of the system?**
  _76 weakly-connected nodes found - possible documentation gaps or missing edges._
- **Should `GitDesk` be split into smaller, more focused modules?**
  _Cohesion score 0.05806783144912641 - nodes in this community are weakly interconnected._
- **Why does `git()` connect `git` to `Secret`, `github.rs`, `GitDesk`, `links.rs`, `git.rs`, `.changes`, `update.rs`, `Result`, `assistant.rs`, `.lines`, `transfer`, `.render`, `preview`?**
  _High betweenness centrality (0.057) - this node is a cross-community bridge._
- **Should `github.rs` be split into smaller, more focused modules?**
  _Cohesion score 0.059466848940533154 - nodes in this community are weakly interconnected._
- **Why does `Result` connect `Result` to `Secret`, `GitDesk`, `github.rs`, `links.rs`, `git.rs`, `update.rs`, `assistant.rs`, `.lines`, `git`, `.history`, `transfer`, `preview`?**
  _High betweenness centrality (0.048) - this node is a cross-community bridge._