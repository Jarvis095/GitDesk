use super::*;

impl GitDesk {

    /// One line of the branch list: a heading, a branch, a worktree or a stash.
    fn ref_line(&self, repo: &git::Snapshot, line: &RefLine, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        // The picked worktree, for as long as it is still one of the repository's.
        let worktree = self
            .worktree_selection
            .as_ref()
            .filter(|path| repo.worktrees.contains(path));
        match *line {
            RefLine::Heading(ref label) => section(label.clone(), cx).h(px(ROW)).into_any_element(),
            RefLine::Branch { group, remote, index } => {
                let names = match group {
                    RECENT_BRANCHES => &repo.recent,
                    LOCAL_BRANCHES => &repo.local,
                    _ => &repo.remote,
                };
                let name = &names[index];
                let branch = name.clone();
                let active = self.branch_selection.as_ref().map_or(
                    !remote
                        && name == &repo.branch
                        && self.stash_selection.is_none()
                        && worktree.is_none(),
                    |(n, r)| n == name && *r == remote,
                );
                let (_, quiet) = row_inks(active, cx);
                const TAG: f32 = 52.;
                let current = !remote && name == &repo.branch;
                let button = self.row_action(
                    format!("branch-{group}-{index}"),
                    name.clone(),
                    row_text(compact, 24. + 12. + if current { TAG + 8. } else { 0. }),
                    active,
                    cx,
                    move |app, _, cx| {
                        app.stash_selection = None;
                        app.worktree_selection = None;
                        app.branch_selection = Some((branch.clone(), remote));
                        app.details = Details::default();
                        cx.notify();
                    },
                );
                list_row(active, cx)
                    .h(px(ROW))
                    .child(div().flex_1().min_w_0().child(button))
                    .when(current, |line| {
                        line.child(
                            div()
                                .w(px(TAG))
                                .flex_shrink_0()
                                .text_right()
                                .text_size(px(12.))
                                .text_color(quiet)
                                .child("Current"),
                        )
                    })
                    .into_any_element()
            }
            RefLine::Worktree(index) => {
                let path = &repo.worktrees[index];
                let picked = path.clone();
                let active = worktree == Some(path);
                list_row(active, cx)
                    .h(px(ROW))
                    .child(div().flex_1().min_w_0().child(self.row_action(
                        format!("worktree-{index}"),
                        folder_name(path),
                        row_text(compact, 24. + 12.),
                        active,
                        cx,
                        move |app, _, cx| {
                            app.worktree_selection = Some(picked.clone());
                            app.stash_selection = None;
                            app.branch_selection = None;
                            app.details = Details::default();
                            cx.notify();
                        },
                    )))
                    .into_any_element()
            }
            RefLine::Stash(index) => {
                let (reference, title) = &repo.stashes[index];
                let stash = reference.clone();
                let subject = title.clone();
                let active = self.stash_selection.as_ref() == Some(reference);
                list_row(active, cx)
                    .h(px(ROW))
                    .child(div().flex_1().min_w_0().child(self.row_action(
                        format!("stash-{index}"),
                        title.clone(),
                        row_text(compact, 24. + 12.),
                        active,
                        cx,
                        move |app, w, cx| {
                            let reference = stash.clone();
                            app.stash_selection = Some(reference.clone());
                            app.worktree_selection = None;
                            app.branch_selection = None;
                            app.inspect(subject.clone(), w, cx, move |root| {
                                git::preview(
                                    root,
                                    &[
                                        "stash",
                                        "show",
                                        "--include-untracked",
                                        "--patch",
                                        &reference,
                                    ],
                                )
                            });
                        },
                    )))
                    .into_any_element()
            }
        }
    }

    pub(crate) fn branches(&self, repo: &git::Snapshot, compact: bool, cx: &mut Context<Self>) -> Div {
        let query = self.filter.read(cx).value().to_lowercase();
        // The picked worktree, for as long as it is still one of the repository's.
        let worktree = self
            .worktree_selection
            .as_ref()
            .filter(|path| repo.worktrees.contains(path));
        let mut lines = Vec::new();
        // Recent branches lead while nothing is being searched for.
        let recent: &[String] = if query.is_empty() { &repo.recent } else { &[] };
        for (group, remote, names) in [
            (RECENT_BRANCHES, false, recent),
            (LOCAL_BRANCHES, false, repo.local.as_slice()),
            (REMOTE_BRANCHES, true, repo.remote.as_slice()),
        ] {
            let mut names = names
                .iter()
                .enumerate()
                .filter(|(_, name)| name.to_lowercase().contains(&query))
                .map(|(index, _)| RefLine::Branch { group, remote, index })
                .peekable();
            if names.peek().is_none() {
                continue;
            }
            lines.push(RefLine::Heading(group.into()));
            lines.extend(names);
        }
        if lines.is_empty() {
            lines.push(RefLine::Heading(
                if query.is_empty() {
                    "No branches yet"
                } else {
                    "No matching branches"
                }
                .into(),
            ));
        }
        if self.show_branch_tools {
            lines.push(RefLine::Heading(plural(repo.worktrees.len(), "worktree", "worktrees").into()));
            lines.extend((0..repo.worktrees.len()).map(RefLine::Worktree));
            lines.push(RefLine::Heading(plural(repo.stashes.len(), "stash", "stashes").into()));
            lines.extend((0..repo.stashes.len()).map(RefLine::Stash));
        }
        // Only the lines in view are built, so hundreds of remote branches cost no more than a few.
        let count = lines.len();
        let render = cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
            let Some(repo) = app.repo.as_ref() else {
                return Vec::new();
            };
            lines
                .get(range)
                .unwrap_or_default()
                .iter()
                .map(|line| app.ref_line(repo, line, compact, cx))
                .collect()
        });
        let list = div()
            .relative()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                uniform_list("ref-list", count, render)
                    .track_scroll(&self.ref_scroll)
                    .size_full(),
            )
            .vertical_scrollbar(&self.ref_scroll);
        let sidebar = sidebar(compact, cx)
            .child(
                self.list_head(
                    plural(repo.local.len(), "local branch", "local branches"),
                    format!("{} remote", grouped_count(repo.remote.len())),
                    "Filter branches",
                    cx,
                )
                .border_b_1()
                .border_color(rule(cx)),
            )
            .child(list)
            .child(
                row()
                    .flex_shrink_0()
                    .flex_wrap()
                    .p_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(rule(cx))
                    .bg(cx.theme().muted)
                    .child(self.action(
                        "new-branch",
                        "New branch…",
                        false,
                        false,
                        cx,
                        |app, w, cx| app.open_form(Form::NewBranch(None), w, cx),
                    ))
                    .when(self.show_branch_tools, |p| {
                        p.child(self.action(
                            "new-worktree",
                            "New worktree…",
                            false,
                            false,
                            cx,
                            |app, w, cx| app.open_form(Form::NewWorktree, w, cx),
                        ))
                    })
                    .child(
                        self.action(
                            "branch-tools",
                            if self.show_branch_tools {
                                "Hide worktrees and stashes"
                            } else {
                                "Worktrees and stashes"
                            },
                            false,
                            false,
                            cx,
                            |app, _, cx| {
                                app.show_branch_tools = !app.show_branch_tools;
                                if !app.show_branch_tools {
                                    app.worktree_selection = None;
                                    if app.stash_selection.take().is_some() {
                                        app.details = Details::default();
                                    }
                                }
                                cx.notify();
                            },
                        )
                        .ghost(),
                    ),
            );
        let mut detail = column().flex_1().min_w_0().min_h_0().overflow_hidden();
        if let Some(path) = worktree {
            let folder = PathBuf::from(path);
            // Git lists the repository's own folder first. It is not a worktree to move or
            // remove, and neither is the one this window has open.
            let main = repo.worktrees.first() == Some(path);
            let open = folder == repo.root;
            let (renamed, removed) = (path.clone(), words(&["worktree", "remove", "--", path]));
            detail = detail.child(
                column()
                    .flex_shrink_0()
                    .px_5()
                    .pt_3()
                    .pb_3()
                    .gap_2()
                    .child(title(folder_name(path), compact))
                    .child(caption(
                        format!(
                            "{} \u{b7} {path}",
                            match (open, main) {
                                (true, _) => "Open in this window",
                                (_, true) => "The repository's own folder",
                                _ => "Linked worktree",
                            }
                        ),
                        cx,
                    ))
                    .child(
                        row()
                            .flex_wrap()
                            .gap_2()
                            .child(self.action(
                                "open-worktree",
                                "Open worktree",
                                true,
                                open,
                                cx,
                                move |app, w, cx| app.open(folder.clone(), w, cx),
                            ))
                            .child(self.action(
                                "rename-worktree",
                                "Rename…",
                                false,
                                open || main,
                                cx,
                                move |app, w, cx| {
                                    app.open_form(Form::RenameWorktree(renamed.clone()), w, cx)
                                },
                            ))
                            .child(self.action(
                                "delete-worktree",
                                "Delete worktree",
                                false,
                                open || main,
                                cx,
                                move |app, w, cx| {
                                    let removed = removed.clone();
                                    app.ask(
                                        "Delete this worktree?",
                                        "Its folder is removed. The branch and its commits stay in the repository.",
                                        "Delete worktree",
                                        w,
                                        cx,
                                        move |app, w, cx| {
                                            app.worktree_selection = None;
                                            app.command(removed, "Deleting worktree…", w, cx)
                                        },
                                    )
                                },
                            )),
                    ),
            );
        } else if let Some(reference) = &self.stash_selection {
            detail = detail.child(
                column()
                    .flex_shrink_0()
                    .px_5()
                    .pt_3()
                    .pb_3()
                    .gap_2()
                    .child(title(
                        repo.stashes
                            .iter()
                            .find(|(key, _)| key == reference)
                            .map(|(_, subject)| subject)
                            .unwrap_or(reference)
                            .clone(),
                        compact,
                    ))
                    .child(
                        row()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                self.git_button(
                                    "restore-stash",
                                    "Restore changes",
                                    words(&["stash", "apply", reference]),
                                    Some(
                                        "Apply this stash to the working tree? The stash will be kept.",
                                    ),
                                    cx,
                                )
                                .primary(),
                            )
                            .child(self.git_button(
                                "drop-stash",
                                "Discard stash",
                                words(&["stash", "drop", reference]),
                                Some("Permanently discard this stash?"),
                                cx,
                            )),
                    ),
            );
        } else {
            let (name, remote) = self
                .branch_selection
                .clone()
                .unwrap_or((repo.branch.clone(), false));
            let current = !remote && name == repo.branch;
            let mut lead = row().flex_wrap().gap_2();
            let mut combine = None;
            if !current {
                let branch = name.clone();
                let switch = if remote {
                    words(&["switch", "--track", "--", &name])
                } else {
                    words(&["switch", "--", &name])
                };
                let target = name.clone();
                lead = lead
                    .child(self.action(
                        "switch",
                        "Switch to this branch",
                        true,
                        false,
                        cx,
                        move |app, w, cx| app.switch_branch(switch.clone(), target.clone(), w, cx),
                    ))
                    .child(self.action(
                        "compare",
                        "Compare branches",
                        false,
                        false,
                        cx,
                        move |app, w, cx| {
                            let branch = branch.clone();
                            app.inspect(format!("Compare {branch}"), w, cx, move |root| {
                                let range = format!("HEAD...{branch}");
                                git::preview(
                                    root,
                                    &["log", "--left-right", "--oneline", &range, "--"],
                                )
                            });
                        },
                    ));
                let merge = |key: &'static str, label: &'static str, squash, cx: &mut Context<Self>| {
                    let branch = name.clone();
                    self.action(key, label, false, false, cx, move |app, w, cx| {
                        app.merge_branch(branch.clone(), squash, w, cx)
                    })
                };
                combine = Some(
                    row()
                        .child(merge("merge", "Merge into current", false, cx))
                        .child(self.git_button(
                            "rebase",
                            "Rebase current onto this",
                            words(&["rebase", "--", &name]),
                            Some("Rebase the current branch onto the selected branch?"),
                            cx,
                        ))
                        .child(merge("squash", "Squash and merge", true, cx)),
                );
            }
            if current {
                lead = lead.child(self.action(
                    "preview-pull-request",
                    "Preview pull request",
                    false,
                    repo.origin.is_none(),
                    cx,
                    |app, w, cx| app.create_pull_request(w, cx),
                ));
            }
            let viewed = name.clone();
            lead = lead.child(self.action(
                "branch-github",
                "View on GitHub",
                false,
                repo.origin.is_none(),
                cx,
                move |app, _, cx| {
                    // The page is on the origin repository, so its remote name is dropped.
                    let branch = viewed.strip_prefix("origin/").unwrap_or(&viewed);
                    app.view_on_github(&format!("/tree/{}", github::encoded(branch)), cx);
                },
            ));
            let mut manage = None;
            if remote {
                let deleted = name.clone();
                manage = Some(row().child(self.action(
                    "delete-remote-branch",
                    "Delete remote branch",
                    false,
                    false,
                    cx,
                    move |app, w, cx| {
                        let name = deleted.clone();
                        app.ask(
                            &format!("Delete {name} on the remote?"),
                            "The branch is removed for everyone who uses this remote. Local branches are kept.",
                            "Delete",
                            w,
                            cx,
                            move |app, w, cx| {
                                app.mutate("Deleting remote branch…", w, cx, move |root| {
                                    git::delete_remote_branch(root, &name)
                                })
                            },
                        );
                    },
                )));
            }
            if !remote && repo.local.contains(&name) {
                let selected = name.clone();
                let mut buttons = row().child(self.action(
                    "rename",
                    "Rename",
                    false,
                    false,
                    cx,
                    move |app, w, cx| app.open_form(Form::RenameBranch(selected.clone()), w, cx),
                ));
                if name != repo.branch {
                    buttons = buttons
                        .child(self.git_button(
                            "delete-branch",
                            "Delete merged branch",
                            words(&["branch", "-d", "--", &name]),
                            Some("Delete this local branch if it is fully merged?"),
                            cx,
                        ))
                        .child(self.git_button(
                            "force-delete-branch",
                            "Delete unmerged branch",
                            words(&["branch", "-D", "--", &name]),
                            Some(
                                "Delete this local branch even if its commits are not merged? Commits that exist only on it will be lost.",
                            ),
                            cx,
                        ));
                }
                manage = Some(buttons);
            }
            detail = detail
                .child(
                    column()
                        .flex_shrink_0()
                        .px_5()
                        .pt_3()
                        .pb_3()
                        .gap_2()
                        .child(title(name.clone(), compact))
                        .child(caption(
                            if !current {
                                if remote {
                                    format!(
                                        "Remote branch · Compare with {} before switching.",
                                        repo.branch
                                    )
                                } else {
                                    format!("Local branch · You are working on {}.", repo.branch)
                                }
                            } else if repo.upstream.is_empty() {
                                "Current branch · No upstream configured".into()
                            } else if repo.ahead == 0 && repo.behind == 0 {
                                format!("Current branch · Up to date with {}", repo.upstream)
                            } else {
                                let mut counts = Vec::new();
                                if repo.ahead > 0 {
                                    counts.push(format!("{} ahead", repo.ahead));
                                }
                                if repo.behind > 0 {
                                    counts.push(format!("{} behind", repo.behind));
                                }
                                format!(
                                    "Current branch · {} · {}",
                                    repo.upstream,
                                    counts.join(", ")
                                )
                            },
                            cx,
                        ))
                        .child(lead.pt_1()),
                )
                .children(combine.map(|buttons| action_group("Combine", buttons, cx)))
                .children(manage.map(|buttons| action_group("Manage", buttons, cx)));
        }
        if self.stash_selection.is_some() || !self.details.title.is_empty() {
            let pull_request = self.details.pull_request.clone().filter(|_| self.stash_selection.is_none());
            let heading = match &pull_request {
                _ if self.stash_selection.is_some() => "Stashed changes".to_owned(),
                Some((base, commits)) => format!(
                    "Pull request into {base} · {}",
                    plural(*commits, "commit", "commits")
                ),
                None => "Commit comparison".to_owned(),
            };
            let open = pull_request.map(|(base, _)| {
                self.action("open-pull-request", "Create pull request", true, false, cx, move |app, _, cx| {
                    app.open_pull_request_form(&base, cx)
                })
                .h(px(30.))
            });
            detail = detail
                .child(
                    row()
                        .flex_shrink_0()
                        .justify_between()
                        .h(px(38.))
                        .px_5()
                        .bg(cx.theme().muted)
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(readable("branch-patch-heading", heading))
                        .children(open),
                )
                .child(self.patch_view("branch-patch", false, false, cx));
        } else if worktree.is_none()
            && self
                .branch_selection
                .as_ref()
                .is_none_or(|(name, _)| *name == repo.branch)
        {
            if let Some(commit) = repo.commits.first() {
                let local = repo.unpushed.contains(&commit.id);
                detail = detail.child(
                    column()
                        .px_5()
                        .py_3()
                        .gap_2()
                        .border_t_1()
                        .border_color(rule(cx))
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(cx.theme().muted_foreground)
                                .child(readable("latest-commit-heading", "Latest commit")),
                        )
                        .child(
                            row()
                                .gap_2()
                                .child(stop(10., !local, cx.theme().foreground))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .text_size(px(12.))
                                        .child(readable(
                                            "latest-commit-short",
                                            commit.short.clone(),
                                        )),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .one_line()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(readable(
                                            "latest-commit-subject",
                                            commit.subject.clone(),
                                        )),
                                ),
                        )
                        .child(caption(
                            if local {
                                format!("{} · {} · not pushed", commit.author, commit.date)
                            } else {
                                format!("{} · {}", commit.author, commit.date)
                            },
                            cx,
                        ))
                        .child(row().child(self.action(
                            "branch-history",
                            "View commit history",
                            false,
                            false,
                            cx,
                            |app, w, cx| app.navigate(Page::History, w, cx),
                        ))),
                );
            }
        }
        div().flex().flex_1().min_h_0().child(sidebar).child(detail)
    }
}
