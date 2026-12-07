use super::*;

impl GitDesk {

    /// History is the tracking record: one stop per commit on a single track. A filled stop
    /// has reached the remote; a hollow one is still local.
    /// One commit in History's list. Only the rows in view are built.
    pub(crate) fn commit_row(&self, repo: &git::Snapshot, ix: usize, compact: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        const STOP: f32 = 52.;
        let commit = &repo.commits[ix];
        let last = repo.commits.len().saturating_sub(1);
        let entry = commit.clone();
        let active = self.history_id.as_ref() == Some(&commit.id)
            || self.history_run.contains(&commit.id);
        let local = repo.unpushed.contains(&commit.id);
        let (ink, quiet) = row_inks(active, cx);
        let paper = if active {
            cx.theme().foreground
        } else {
            cx.theme().background
        };
        // The track runs through the row; it starts at the newest stop and ends at the oldest.
        let track = div()
            .relative()
            .w(px(22.))
            .h(px(STOP))
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .left(px(10.))
                    .w(px(2.))
                    .top(px(if ix == 0 { STOP / 2. } else { 0. }))
                    .bottom(px(if ix == last { STOP / 2. } else { 0. }))
                    .bg(ink),
            )
            .child(
                div()
                    .absolute()
                    .left(px(5.))
                    .top(px(STOP / 2. - 6.))
                    .size(px(12.))
                    .rounded_full()
                    .border_2()
                    .border_color(ink)
                    .bg(if local { paper } else { ink }),
            );
        // A commit in the selection drags the whole selection with it.
        let dragged = if self.history_run.len() > 1 && self.history_run.contains(&commit.id) {
            DraggedCommits {
                ids: self.history_run.clone(),
                label: plural(self.history_run.len(), "commit", "commits").into(),
            }
        } else {
            DraggedCommits { ids: vec![commit.id.clone()], label: commit.subject.clone().into() }
        };
        let zones = cx.has_active_drag().then(|| {
            let zone = |name: &str, landing: Landing| {
                let target = commit.id.clone();
                div()
                    .id(SharedString::from(format!("drop-{name}-{ix}")))
                    .w_full()
                    .on_drop(cx.listener(move |app, dragged: &DraggedCommits, w, cx| {
                        app.drop_commits(&dragged.ids, &target, landing, w, cx)
                    }))
            };
            let edge = cx.theme().foreground;
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .child(zone("above", Landing::Above).h(px(STOP / 4.)).drag_over::<DraggedCommits>(move |style, _, _, _| {
                    style.border_t_4().border_color(edge)
                }))
                .child(zone("into", Landing::Into).flex_1().drag_over::<DraggedCommits>(move |style, _, _, _| {
                    style.border_2().border_color(edge)
                }))
                .child(zone("below", Landing::Below).h(px(STOP / 4.)).drag_over::<DraggedCommits>(move |style, _, _, _| {
                    style.border_b_4().border_color(edge)
                }))
        });
        let button =
            Button::new(format!("commit-{ix}"))
                .tooltip(commit.subject.clone())
                .named(if local {
                    format!("{}, not pushed", commit.subject)
                } else {
                    commit.subject.clone()
                })
                .option(active)
                .map(|b| list_style(b, active, cx))
                .disabled(self.busy)
                .justify_start()
                .w_full()
                .h(px(STOP))
                .pl_3()
                .pr(px(GUTTER))
                .rounded(px(0.))
                .child(
                    row()
                        .w(px(row_text(compact, 12. + GUTTER)))
                        .gap_3()
                        .child(track)
                        .child(
                            column()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .one_line()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(commit.subject.clone()),
                                )
                                .child(
                                    row()
                                        .gap_2()
                                        .text_size(px(12.))
                                        .text_color(quiet)
                                        .children(self.avatars.get(&commit.id).map(|face| {
                                            img(face.clone()).size(px(16.)).rounded_full().flex_shrink_0()
                                        }))
                                        .child(div().flex_1().min_w_0().one_line().child(
                                            if local {
                                                format!(
                                                    "{} · {} · not pushed",
                                                    commit.author, commit.date
                                                )
                                            } else {
                                                format!("{} · {}", commit.author, commit.date)
                                            },
                                        ))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .font_family(
                                                    cx.theme().mono_font_family.clone(),
                                                )
                                                .child(commit.short.clone()),
                                        ),
                                ),
                        ),
                )
                .on_click(cx.listener(move |app, click: &ClickEvent, w, cx| {
                    // With Shift, every commit from the selected one to this one is taken;
                    // with Ctrl, this one is added to the selection or taken out of it.
                    let from = app.history_id.clone().filter(|_| click.modifiers().shift);
                    if app.bisect_bad.is_none() && click.modifiers().secondary(cx) {
                        app.toggle_commit(&entry.id, w, cx);
                        return;
                    }
                    match from.filter(|_| app.bisect_bad.is_none()) {
                        Some(from) => app.select_run(&from, &entry.id, w, cx),
                        None => app.select_commit(&entry, w, cx),
                    }
                }));
        div()
            .id(SharedString::from(format!("commit-drag-{ix}")))
            .relative()
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .child(button)
            .children(zones)
    }

    pub(crate) fn history(&self, repo: &git::Snapshot, compact: bool, cx: &mut Context<Self>) -> Div {
        let query = self.filter.read(cx).value().to_lowercase();
        let searching = self.history_search;
        let hits = self.history_hits.as_deref();
        let shown: Vec<usize> = repo
            .commits
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                if searching {
                    // Git already matched the changed lines; an empty query shows everything.
                    query.is_empty() || hits.is_some_and(|hits| hits.contains(&c.id))
                } else {
                    [&c.subject, &c.author, &c.short]
                        .iter()
                        .any(|value| value.to_lowercase().contains(&query))
                }
            })
            .map(|(ix, _)| ix)
            .collect();
        let matches = shown.len();
        let list = if matches == 0 {
            section(
                if searching && !query.is_empty() && hits.is_none() {
                    "Looking through the changes…"
                } else if repo.commits.is_empty() {
                    "No commits yet"
                } else if searching && !query.is_empty() {
                    "No commit changes this text"
                } else {
                    "No matching commits"
                },
                cx,
            )
            .into_any_element()
        } else {
            // Only the rows in view are built, so a long history costs no more than a short one.
            let render = cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let Some(repo) = app.repo.as_ref() else {
                    return Vec::new();
                };
                shown
                    .get(range)
                    .unwrap_or_default()
                    .iter()
                    .map(|&ix| app.commit_row(repo, ix, compact, cx))
                    .collect()
            });
            uniform_list("history-list", matches, render)
                .track_scroll(&self.commit_scroll)
                .size_full()
                .into_any_element()
        };
        let sidebar = sidebar(compact, cx)
            .child(
                self.list_head(
                    if repo.commits.len() == 200 {
                        "Latest 200 commits".to_owned()
                    } else {
                        plural(repo.commits.len(), "commit", "commits")
                    },
                    // The status bar already says when there is no upstream.
                    if searching {
                        format!("{} change this text", plural(matches, "commit", "commits"))
                    } else if repo.upstream.is_empty() {
                        String::new()
                    } else if repo.unpushed.is_empty() {
                        "All pushed".to_owned()
                    } else {
                        format!("{} not pushed", repo.unpushed.len())
                    },
                    "Filter commits",
                    cx,
                )
                .border_b_1()
                .border_color(rule(cx)),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .overflow_hidden()
                    .child(list)
                    .vertical_scrollbar(&self.commit_scroll)
                    // Over the list's foot, so that no row moves under the pointer.
                    .children(cx.has_active_drag().then(|| {
                let branches = repo.local.iter().filter(|branch| **branch != repo.branch);
                row()
                    .flex_wrap()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .px_3()
                    .py_2()
                    .bg(cx.theme().background)
                    .border_t_1()
                    .border_color(rule(cx))
                    .child(caption("Cherry-pick onto", cx))
                    .children(branches.take(8).enumerate().map(|(ix, branch)| {
                        let edge = cx.theme().foreground;
                        let name = branch.clone();
                        div()
                            .id(SharedString::from(format!("drop-branch-{ix}")))
                            .px_2()
                            .py_1()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(cx.theme().border)
                            .text_size(px(13.))
                            .drag_over::<DraggedCommits>(move |style, _, _, _| style.border_2().border_color(edge))
                            .on_drop(cx.listener(move |app, dragged: &DraggedCommits, w, cx| {
                                let oldest_first = dragged.ids.iter().rev().cloned().collect();
                                app.pick_onto(name.clone(), oldest_first, w, cx)
                            }))
                            .child(branch.clone())
                    }))
            })),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .px_2()
                    .py_1()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(
                        self.action(
                            "history-graph",
                            if self.show_graph {
                                "Hide branch graph"
                            } else {
                                "Show branch graph"
                            },
                            false,
                            repo.commits.is_empty(),
                            cx,
                            |app, _, cx| {
                                app.show_graph = !app.show_graph;
                                cx.notify();
                            },
                        )
                        .ghost(),
                    )
                    .child(
                        self.action(
                            "history-search",
                            if self.history_search {
                                "Changed lines"
                            } else {
                                "Search changed lines"
                            },
                            self.history_search,
                            repo.commits.is_empty(),
                            cx,
                            |app, _, cx| app.toggle_history_search(cx),
                        )
                        .ghost(),
                    ),
            );
        let render_files = cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
            range
                .filter_map(|ix| {
                    let path = app.details.commit_files.get(ix)?;
                    let target = path.clone();
                    Some(
                        app.action(
                            format!("history-file-{ix}"),
                            path.clone(),
                            false,
                            false,
                            cx,
                            move |app, w, cx| app.select_commit_file(target.clone(), w, cx),
                        )
                        .map(|b| {
                            list_style(b, app.details.commit_file.as_ref() == Some(path), cx)
                        })
                        .justify_start()
                        .w_full(),
                    )
                })
                .collect()
        });
        let changed_paths = div()
            .relative()
            .h(px((self.details.commit_files.len().min(3) as f32) * 36.))
            .flex_shrink_0()
            .overflow_hidden()
            .child(
                uniform_list(
                    "history-files",
                    self.details.commit_files.len(),
                    render_files,
                )
                .track_scroll(&self.history_scroll)
                .size_full(),
            )
            .vertical_scrollbar(&self.history_scroll);
        // The commits selected together, while every one of them is still in the list.
        let run: Option<Vec<_>> = self
            .history_run
            .iter()
            .map(|id| repo.commits.iter().find(|commit| commit.id == *id))
            .collect();
        let run = run.filter(|run| run.len() > 1);
        // Whether the selection is a run, shown as one change, or commits apart from each other.
        let in_row = run.as_ref().is_some_and(|run| {
            repo.run(&run[0].id, &run[run.len() - 1].id).as_ref() == Some(&self.history_run)
        });
        let mut actions = row().gap_2();
        if let Some(run) = &run {
            actions = actions.child(self.menu("commit-actions", "Commit actions", cx, || {
                let ids = self.history_run.clone();
                let count = ids.len();
                let copy = ids.join("\n");
                let mut menu = vec![entry("Copy commit SHAs", move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                })];
                // Offered only when every one of them is still this branch's own to rewrite.
                let (oldest, newer) = ids.split_last().expect("a selection of several");
                if let Some(plan) = repo.squash_into(oldest, newer) {
                    menu.push(entry(format!("Squash {count} commits into one"), move |app, w, cx| {
                        let plan = plan.clone();
                        app.ask(
                            &format!("Combine these {count} commits into one?"),
                            "This rewrites commits that are not pushed yet. Uncommitted work is kept.",
                            "Continue",
                            w,
                            cx,
                            move |app, w, cx| {
                                app.undoable("squash");
                                app.mutate("Rewriting commits…", w, cx, move |root| {
                                    git::apply_rewrite(root, &plan)
                                })
                            },
                        )
                    }));
                }
                if in_row {
                    menu.extend(grow_entry(repo, run));
                }
                menu.extend(pick_entries(repo, run));
                menu
            }));
        } else if let Some(sha) = &self.history_id {
            let can_undo = repo
                .commits
                .first()
                .is_some_and(|c| c.id == *sha && !c.parents.is_empty())
                && (repo.upstream.is_empty() || repo.ahead > 0);
            let bisecting = repo.operation == Some("Bisect");
            actions = actions.child(self.menu("commit-actions", "Commit actions", cx, || {
                let (copy, tag, branch, github) = (sha.clone(), sha.clone(), sha.clone(), sha.clone());
                let formatting = sha.clone();
                let mut menu = vec![
                    entry("Copy commit SHA", move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()))
                    }),
                    entry("Mark as formatting commit", move |app, w, cx| {
                        app.mark_formatting(formatting.clone(), w, cx)
                    }),
                    entry("Create tag", move |app, w, cx| {
                        app.open_form(Form::NewTag(tag.clone()), w, cx)
                    }),
                    entry("Create branch from commit", move |app, w, cx| {
                        app.open_form(Form::NewBranch(Some(branch.clone())), w, cx)
                    }),
                    entry("View on GitHub", move |app, _, cx| {
                        app.view_on_github(&format!("/commit/{github}"), cx)
                    }),
                ];
                if !bisecting {
                    let bisect = sha.clone();
                    menu.push(entry("Find what broke (bisect)…", move |app, w, cx| {
                        app.bisect_start(
                            bisect.clone(),
                            w,
                            cx,
                        )
                    }));
                }
                for (label, args, prompt) in [
                    ("Checkout commit", words(&["switch", "--detach", sha]), "Check out this commit in detached HEAD?"),
                    ("Cherry-pick", words(&["cherry-pick", sha]), "Apply this commit to the current branch?"),
                    ("Revert commit", words(&["revert", "--no-edit", sha]), "Create a new commit that reverts this commit?"),
                    ("Reset to commit", words(&["reset", "--mixed", sha]), "Move the current branch to this commit and keep files in the working tree?"),
                    ("Undo last commit", words(&["reset", "--soft", "HEAD^"]), "Undo the last commit and keep its changes staged?"),
                ] {
                    if label == "Undo last commit" && !can_undo {
                        continue;
                    }
                    menu.push(entry(label, move |app, w, cx| {
                        app.confirm(prompt, args.clone(), w, cx)
                    }));
                }
                // Offered only for commits that are still this branch's own to rewrite.
                for (label, rewrite, prompt) in [
                    (
                        "Squash into previous commit",
                        git::Rewrite::Squash,
                        "Combine this commit with the one before it?",
                    ),
                    ("Move up", git::Rewrite::Later, "Move this commit after the one above it?"),
                    ("Move down", git::Rewrite::Earlier, "Move this commit before the one below it?"),
                ] {
                    let Some(plan) = repo.rewrite(sha, rewrite) else {
                        continue;
                    };
                    let what = if label.starts_with("Squash") { "squash" } else { "move" };
                    menu.push(entry(label, move |app, w, cx| {
                        let plan = plan.clone();
                        app.ask(
                            prompt,
                            "This rewrites commits that are not pushed yet. Uncommitted work is kept.",
                            "Continue",
                            w,
                            cx,
                            move |app, w, cx| {
                                app.undoable(what);
                                app.mutate("Rewriting commits…", w, cx, move |root| {
                                    git::apply_rewrite(root, &plan)
                                })
                            },
                        )
                    }));
                }
                if let Some(commit) = repo.commits.iter().find(|commit| commit.id == *sha) {
                    menu.extend(grow_entry(repo, &[commit]));
                    menu.extend(pick_entries(repo, &[commit]));
                }
                for (name, _) in repo.tags.iter().filter(|(_, commit)| commit == sha) {
                    let name = name.clone();
                    menu.push(entry(format!("Delete tag {name}"), move |app, w, cx| {
                        let deleted = name.clone();
                        app.ask(
                            &format!("Delete the tag {name}?"),
                            "The tag is removed from this repository. A copy that was pushed stays on the remote.",
                            "Delete tag",
                            w,
                            cx,
                            move |app, w, cx| {
                                let name = deleted.clone();
                                app.mutate("Deleting tag…", w, cx, move |root| git::delete_tag(root, &name))
                            },
                        )
                    }));
                }
                menu
            }));
        }

        let mut detail = column().flex_1().min_w_0().min_h_0().overflow_hidden();
        if repo.operation == Some("Bisect") {
            detail = detail.child(self.bisect_banner(repo, cx));
        }
        if self.show_graph {
            detail = detail.child(
                column()
                    .px_5()
                    .pt_3()
                    .gap_1()
                    .child(crate::branch_path::strip(
                        &repo.commits,
                        &repo.branch,
                        compact,
                        cx,
                    ))
                    .when(!repo.tags.is_empty(), |graph| {
                        graph.child(caption(
                            format!(
                                "Tags · {}",
                                repo.tags
                                    .iter()
                                    .take(5)
                                    .map(|(name, _)| name.as_str())
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ),
                            cx,
                        ))
                    }),
            );
        }
        if let Some(commit) = repo
            .commits
            .iter()
            .find(|c| self.history_id.as_ref() == Some(&c.id))
        {
            let local = repo.unpushed.contains(&commit.id);
            // Side by side when there is a diff to split, as on the Changes page.
            let split = !self.details.patch.binary
                && self.details.commit_file.is_some()
                && if compact {
                    self.compact_split
                } else {
                    self.split
                };
            detail = detail
                .child(
                    column()
                        .id("commit-description")
                        .max_h(relative(0.32))
                        .flex_shrink_0()
                        .overflow_y_scrollbar()
                        .h_auto()
                        .px_5()
                        .py_3()
                        .gap_2()
                        .child(heading(match &run {
                            Some(run) => plural(run.len(), "commit", "commits"),
                            None => commit.subject.clone(),
                        }))
                        .child(
                            row()
                                .flex_wrap()
                                .gap_x_3()
                                .children(self.avatars.get(&commit.id).filter(|_| run.is_none()).map(
                                    |face| img(face.clone()).size(px(20.)).rounded_full().flex_shrink_0(),
                                ))
                                .child(caption(
                                    match &run {
                                        Some(run) if in_row => format!(
                                            "{} to {} · shown as one change",
                                            run[run.len() - 1].short,
                                            run[0].short
                                        ),
                                        Some(_) => "Not one after another, so there is no one change to show".to_owned(),
                                        None => format!("{} · {}", commit.author, commit.date),
                                    },
                                    cx,
                                ))
                                .when(run.is_none(), |meta| {
                                    meta.child(
                                        div()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_size(px(12.))
                                            .child(readable("commit-short", commit.short.clone())),
                                    )
                                })
                                .when(run.is_none() && !repo.upstream.is_empty(), |meta| {
                                    meta.child(
                                        row()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .size(px(10.))
                                                    .rounded_full()
                                                    .border_2()
                                                    .border_color(cx.theme().foreground)
                                                    .when(!local, |stop| {
                                                        stop.bg(cx.theme().foreground)
                                                    }),
                                            )
                                            .child(caption(
                                                if local {
                                                    "Not pushed".to_owned()
                                                } else {
                                                    format!("On {}", repo.upstream)
                                                },
                                                cx,
                                            )),
                                    )
                                })
                                .child(div().flex_1())
                                .child(actions),
                        )
                        .when(!self.details.commit_body.is_empty(), |p| {
                            p.child(div().child(self.details.commit_body.clone()))
                        }),
                )
                .when_some(self.details.commit_file.as_ref(), |p, path| {
                    let count = self.details.commit_files.len();
                    let toggle = (!self.details.patch.binary)
                        .then(|| self.split_toggle(split, compact, cx));
                    let context = (!self.details.patch.binary).then(|| {
                        let path = path.clone();
                        self.action("whole-file", self.context_label(), false, false, cx, move |app, w, cx| {
                            app.whole_file = !app.whole_file;
                            app.select_commit_file(path.clone(), w, cx);
                        })
                        .ghost()
                        .small()
                        .h(px(26.))
                    });
                    p.child(
                        row()
                            .flex_shrink_0()
                            .min_h(px(38.))
                            .px_5()
                            .bg(cx.theme().muted)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .one_line()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(readable("history-selected-file", path.clone())),
                            )
                            .when(count > 1, |r| {
                                r.child(
                                    self.action(
                                        "choose-commit-file",
                                        if self.show_history_files {
                                            "Hide files".to_owned()
                                        } else {
                                            format!("Browse {} files", grouped_count(count))
                                        },
                                        false,
                                        false,
                                        cx,
                                        |app, _, cx| {
                                            app.show_history_files = !app.show_history_files;
                                            cx.notify();
                                        },
                                    )
                                    .small()
                                    .h(px(26.)),
                                )
                            })
                            .children(context)
                            .children(toggle),
                    )
                    .when(count > 1 && self.show_history_files, |pane| {
                        pane.child(changed_paths)
                    })
                })
                .when(split, |pane| {
                    pane.child(side_labels(
                        if run.is_some() {
                            ["Before these commits", "After these commits"]
                        } else {
                            ["Before this commit", "This commit"]
                        },
                        cx,
                    ))
                })
                .map(|pane| {
                    if run.is_some() && !in_row {
                        pane.child(empty(
                            "Several separate commits",
                            "Cherry-pick them, squash them, or drag them onto another commit or a branch. A diff is shown for commits that follow one another.",
                            cx,
                        ))
                    } else {
                        pane.child(self.patch_view("commit-patch", split, false, cx))
                    }
                });
        } else {
            detail = detail.child(empty(
                "No commit selected",
                if repo.commits.is_empty() {
                    "Commit your first change to start this history."
                } else {
                    "Choose a commit to review its files."
                },
                cx,
            ));
        }
        div()
            .flex()
            .size_full()
            .min_h_0()
            .child(sidebar)
            .child(detail)
    }
}
