use super::*;

impl GitDesk {

    /// One line of the changed files list. Every row has the same columns: its number, the
    /// checkbox, the status letter, the path, then the lines added and removed.
    pub(crate) fn file_row(
        &self,
        files: &git::ChangedFiles,
        entry: git::FileRow,
        number: usize,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let git::FileRow { index, staged } = entry;
        let file = &files.entries[index];
        // With a group selected, the highlight marks the group; otherwise the open file.
        let is_selected = if self.selected.is_empty() {
            self.current_file
                .as_ref()
                .is_some_and(|(f, s)| *s == staged && f.path == file.path)
        } else {
            self.selected.contains(&(file.path.clone(), staged))
        };
        let (ink, quiet) = row_inks(is_selected, cx);
        let count = self.group_size(&file.path, staged);
        let conflict = file.has_conflict();
        let mixed = !conflict && file.has_staged() && file.has_work();
        let selection = file.clone();
        let target = file.clone();
        // The row paints hover and selection, so its buttons stay clear on either ground.
        let clear = || {
            gpui_component::button::ButtonCustomVariant::new(cx)
                .color(cx.theme().transparent)
                .foreground(ink)
                .hover(cx.theme().transparent)
                .active(cx.theme().transparent)
        };
        let stage = Button::new(format!("stage-{staged}-{}", file.path))
            .checked(staged)
            .custom(clear())
            .w(px(28.))
            .h(px(28.))
            .p_0()
            .tooltip(if count == 1 {
                format!("{} {}", if staged { "Unstage" } else { "Stage" }, file.path)
            } else {
                format!(
                    "{} {count} selected files",
                    if staged { "Unstage" } else { "Stage" }
                )
            })
            .disabled(self.busy || conflict)
            .child(checkbox(staged, is_selected, cx))
            .on_click(cx.listener(move |app, _, window, cx| {
                app.include(&target, staged, window, cx)
            }));
        let (folder, filename) = file
            .path
            .rsplit_once('/')
            .unwrap_or(("", file.path.as_str()));
        let change = if conflict {
            'U'
        } else if staged {
            file.index
        } else {
            file.work_tree
        };
        let (status, _, _) = file_status(change, cx);
        let layer = if staged { "Staged" } else { "Unstaged" };
        const PART: f32 = 84.;
        let lines = files.lines(entry);
        // Every other column of the row is fixed, so the name takes what is left.
        let name_width = row_text(
            narrow,
            12. + 22. + 8. + 28. + 8. + 18. + 8. + GUTTER
                + if mixed { PART + 8. } else { 0. }
                + lines.map_or(0., |lines| line_counts_width(lines) + 8.),
        );
        let click = Button::new(format!("file-{staged}-{index}"))
            .tooltip(file.path.clone())
            .named(if mixed {
                format!("{}, {status}, {layer}", file.path)
            } else {
                format!("{}, {status}", file.path)
            })
            .option(is_selected)
            .disabled(self.busy)
            .custom(clear())
            .justify_start()
            .h(px(ROW - 1.))
            .px_0()
            .child(
                row()
                    .gap_0()
                    .w(px(name_width))
                    .when(!folder.is_empty(), |path| {
                        path.child(
                            div()
                                .min_w_0()
                                .one_line()
                                .text_color(quiet)
                                .child(folder.to_owned()),
                        )
                        .child(div().flex_shrink_0().text_color(quiet).child("/"))
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            // A long name leaves its folder room for an ellipsis, so the slash
                            // never stands alone and reads as the root.
                            .max_w(px(name_width - if folder.is_empty() { 0. } else { 26. }))
                            .one_line()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(filename.to_owned()),
                    ),
            )
            .on_click(cx.listener(move |app, _, window, cx| {
                app.click_file(selection.clone(), staged, window, cx)
            }));
        let view = cx.weak_entity();
        let target = file.clone();
        let editors = self.editors.clone();
        let skip_blame = self
            .root()
            .is_some_and(|root| root.join(git::BLAME_IGNORE).is_file());
        let content = row()
            .w_full()
            .h(px(ROW))
            .pl_3()
            .pr(px(GUTTER))
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_color(ink)
            .when(is_selected, |r| r.bg(cx.theme().muted))
            .when(!is_selected, |r| {
                r.hover(|style| style.bg(cx.theme().accent))
            })
            .child(
                div()
                    .w(px(22.))
                    .flex_shrink_0()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(11.))
                    .text_color(quiet)
                    .child(format!("{number:02}")),
            )
            .child(stage)
            .child(status_box(change, cx))
            .child(div().flex_1().min_w_0().overflow_hidden().child(click))
            .when(mixed, |r| {
                r.child(
                    div()
                        .w(px(PART))
                        .flex_shrink_0()
                        .text_right()
                        .text_size(px(12.))
                        .text_color(quiet)
                        .child(if staged {
                            "staged part"
                        } else {
                            "unstaged part"
                        }),
                )
            })
            .children(lines.map(|lines| line_counts(lines, is_selected, cx)));
        // The id keeps each row's menu state separate inside the virtual list.
        div()
            .id(("file-row", index * 2 + usize::from(staged)))
            .w_full()
            .child(content.context_menu(move |menu, _, _| {
                popup(menu, &view, file_menu(&target, staged, count, &editors, skip_blame))
            }))
    }

    pub(crate) fn changes(&self, repo: &git::Snapshot, window: &Window, cx: &mut Context<Self>) -> Div {
        let viewport = window.viewport_size();
        let staged_count = repo.files.staged_count;
        let count = repo.files.visible().len();
        let has_work = repo.files.entries.iter().any(|file| file.has_work());
        let all_staged = staged_count > 0 && !has_work;
        // Whole-list actions are off while a filter hides files they would still change.
        let blocked = repo.operation.is_some()
            || repo.files.conflict_count != 0
            || !self.filter.read(cx).value().is_empty();
        let stage_all = Button::new("stage-all")
            .checked(all_staged)
            .ghost()
            .w(px(28.))
            .h(px(28.))
            .p_0()
            .tooltip(if all_staged {
                "Unstage all files"
            } else {
                "Stage all files"
            })
            .disabled(self.busy || blocked || repo.files.entries.is_empty())
            .child(checkbox(all_staged, false, cx))
            .on_click(cx.listener(move |app, _, window, cx| {
                app.mutate(
                    if all_staged {
                        "Unstaging files…"
                    } else {
                        "Staging files…"
                    },
                    window,
                    cx,
                    move |root| {
                        if all_staged {
                            git::unstage(root, &[".".to_owned()])
                        } else {
                            git::git(root, &["add", "--all"])
                        }
                    },
                );
            }));
        let short = viewport.height < scaled(740., cx);
        let narrow = viewport.width < scaled(1080., cx);
        let expanded = self.more_commit;
        // The column heads sit over the same columns as every row beneath them.
        let heads = row()
            .h(px(30.))
            .flex_shrink_0()
            .pl_3()
            .pr(px(GUTTER))
            .gap_2()
            .border_b_1()
            .border_color(rule(cx))
            .text_size(px(12.))
            .text_color(cx.theme().muted_foreground)
            .child(div().w(px(22.)).flex_shrink_0().child("No."))
            .child(stage_all)
            .child(div().flex_1().min_w_0().child("File"))
            .when(repo.files.staged_lines.is_some(), |r| r.child("Lines"));
        let mut files = column()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(!repo.files.entries.is_empty(), |files| files.child(heads));
        if count == 0 {
            files = files.child(section(
                if repo.files.entries.is_empty() {
                    "Working tree clean"
                } else {
                    "No matching files"
                },
                cx,
            ));
        } else {
            let render = cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let Some(repo) = app.repo.as_ref() else {
                    return Vec::new();
                };
                let first = range.start;
                repo.files
                    .visible()
                    .get(range)
                    .unwrap_or_default()
                    .iter()
                    .enumerate()
                    .map(|(offset, &row)| app.file_row(&repo.files, row, first + offset + 1, narrow, cx))
                    .collect()
            });
            // The list is as tall as its rows, so the total sits right under the last one,
            // and it gives way first when the window is short.
            files = files.child(
                div()
                    .relative()
                    .h(px(count as f32 * ROW))
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        uniform_list("working-files", count, render)
                            .track_scroll(&self.file_scroll)
                            .size_full(),
                    )
                    .vertical_scrollbar(&self.file_scroll),
            );
        }
        // A short window keeps the rows; the list head already says how many are staged.
        if repo.operation.is_none() && !repo.files.entries.is_empty() && !short {
            files = files.child(
                row()
                    .h(px(38.))
                    .flex_shrink_0()
                    .pl_3()
                    .pr(px(GUTTER))
                    .justify_between()
                    .border_t_1()
                    .border_color(rule(cx))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(readable(
                        "staged-total",
                        if staged_count == 0 {
                            "Nothing staged".to_owned()
                        } else {
                            format!("Staged · {}", plural(staged_count, "file", "files"))
                        },
                    ))
                    .children(
                        repo.files
                            .staged_lines
                            .filter(|_| staged_count > 0)
                            .map(|lines| line_counts(lines, false, cx)),
                    ),
            );
        }
        let summary_length = self.message.read(cx).value().chars().count();
        let mut commit = column()
            .p_3()
            .gap_2()
            .when(repo.operation.is_none(), |panel| {
                panel
                    .child(
                        row()
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(13.))
                                    .child(readable("commit-label", "Summary")),
                            )
                            .child(
                                div()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_size(px(12.))
                                    .text_color(if summary_length > SUMMARY_LENGTH {
                                        cx.theme().danger
                                    } else {
                                        cx.theme().muted_foreground
                                    })
                                    .child(readable(
                                        "summary-length",
                                        format!("{summary_length} / {SUMMARY_LENGTH}"),
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .relative()
                            .child(
                                Input::new(&self.message, "Commit summary")
                                    .h(px(36.))
                                    .disabled(self.busy)
                                    .context_menu(self.spelling_menu(false, cx)),
                            )
                            .child(self.underlines(false, cx)),
                    )
                    .when(expanded || !short, |panel| {
                        // A multi-line field takes Tab as an indent, which left no way out
                        // of this one by keyboard. A commit message has no use for the indent.
                        let menu = self.spelling_menu(true, cx);
                        panel.child(
                            div()
                                .relative()
                                .capture_action(|_: &IndentInline, window, cx| {
                                    window.focus_next(cx);
                                    cx.stop_propagation();
                                })
                                .capture_action(|_: &OutdentInline, window, cx| {
                                    window.focus_prev(cx);
                                    cx.stop_propagation();
                                })
                                .child(
                                    crate::accessibility::input(
                                        Textarea::new(&self.description)
                                            .bg(field_fill(self.busy, cx))
                                            .h(px(if expanded { 76. } else { 54. }))
                                            .disabled(self.busy)
                                            .context_menu(menu),
                                        self.description.clone(),
                                        "Description".into(),
                                        self.busy,
                                        cx,
                                    ),
                                )
                                .child(self.underlines(true, cx)),
                        )
                    })
                    .children(self.compose_help(cx))
                    .when(expanded, |panel| {
                        panel
                            .when(self.show_coauthor, |panel| {
                                panel.child(
                                    Input::new(&self.coauthor, "Co-author")
                                        .h(px(36.))
                                        .disabled(self.busy),
                                )
                            })
                            .when(!self.show_coauthor, |panel| {
                                panel.child(
                                    self.action(
                                        "add-coauthor",
                                        "Add co-author",
                                        false,
                                        false,
                                        cx,
                                        |app, w, cx| {
                                            app.show_coauthor = true;
                                            app.coauthor.focus_handle(cx).focus(w, cx);
                                            cx.notify();
                                        },
                                    )
                                    .ghost()
                                    .justify_start()
                                    .px_0(),
                                )
                            })
                    })
            });
        if let Some(operation) = repo.operation {
            commit = commit
                .child(caption(format!("{operation} in progress"), cx))
                .child(self.operation_actions(operation, repo, cx));
        } else {
            let breaks = self.rule_breaks(cx);
            if let Some(check) = &self.rules {
                if check.found.guarded {
                    commit = commit.child(
                        rule_note(
                            "rule-guarded",
                            format!(
                                "{} is protected on GitHub, so a push straight to it may be refused. Commit to a new branch and open a pull request instead.",
                                repo.branch
                            ),
                            false,
                            cx,
                        )
                        .child(self.action("rule-branch", "New branch", false, false, cx, |app, w, cx| {
                            app.open_form(Form::NewBranch(None), w, cx)
                        })),
                    );
                }
                if check.found.signed && !check.signs {
                    commit = commit.child(rule_note(
                        "rule-signed",
                        format!("Commits to {} must be signed, and Git is not set to sign them.", repo.branch),
                        false,
                        cx,
                    ));
                }
            }
            for (ix, broken) in breaks.iter().enumerate() {
                commit = commit.child(rule_note(format!("rule-break-{ix}"), broken.clone(), true, cx));
            }
            if !self.leaks.is_empty() {
                let first = &self.leaks[0];
                commit = commit.child(
                    rule_note(
                        "leak-warning",
                        if self.leaks.len() == 1 {
                            format!("Looks like a {} in {}:{}. Commit will ask first.", first.kind, first.path, first.line)
                        } else {
                            format!("{} possible secrets in the staged lines, starting at {}:{}. Commit will ask first.", self.leaks.len(), first.path, first.line)
                        },
                        false,
                        cx,
                    )
                    .child(self.action("leak-review", "Review", false, false, cx, |app, w, cx| {
                        app.navigate(Page::Xray, w, cx)
                    })),
                );
            }
            commit = commit
                .child(
                    self.action(
                        "commit",
                        if staged_count == 0 {
                            format!("Commit to {}", repo.branch)
                        } else {
                            format!(
                                "Commit {} to {}",
                                plural(staged_count, "file", "files"),
                                repo.branch
                            )
                        },
                        true,
                        staged_count == 0
                            || self.message.read(cx).value().trim().is_empty()
                            || !breaks.is_empty(),
                        cx,
                        |app, w, cx| app.commit(false, w, cx),
                    )
                    .h(px(42.))
                    .w_full(),
                )
                .when(expanded, |panel| {
                    panel.child(
                        row()
                            .flex_wrap()
                            .child(self.action(
                                "amend",
                                "Amend last",
                                false,
                                repo.commits.is_empty()
                                    || !repo.upstream.is_empty() && repo.ahead == 0,
                                cx,
                                |app, w, cx| app.commit(true, w, cx),
                            ))
                            .child(self.action(
                                "save-stash",
                                "Stash changes",
                                false,
                                false,
                                cx,
                                |app, w, cx| {
                                    app.ask(
                                        "Save the working changes to a stash?",
                                        "Check the selected repository and branch before continuing.",
                                        "Continue",
                                        w,
                                        cx,
                                        |app, w, cx| {
                                            app.mutate("Running Git…", w, cx, |root| git::stash(root, None))
                                        },
                                    )
                                },
                            ))
                            .child(self.action(
                                "discard-all",
                                "Discard all…",
                                false,
                                !has_work || blocked,
                                cx,
                                |app, w, cx| app.discard_all(w, cx),
                            )),
                    )
                })
                .child(
                    row()
                        .flex_wrap()
                        .child(
                            self.action(
                                "commit-options",
                                if expanded {
                                    "Fewer options"
                                } else {
                                    "More options"
                                },
                                false,
                                false,
                                cx,
                                |app, _, cx| {
                                    app.more_commit = !app.more_commit;
                                    cx.notify();
                                },
                            )
                            .ghost()
                            .small()
                            .h(px(24.)),
                        )
                        .when(self.claude_key, |options| {
                            options.child(
                                self.action(
                                    "write-message",
                                    "Write with Claude",
                                    false,
                                    staged_count == 0,
                                    cx,
                                    |app, w, cx| app.write_message(w, cx),
                                )
                                .ghost()
                                .small()
                                .h(px(24.)),
                            )
                        }),
                );
        }
        let pane = sidebar(narrow, cx)
            .child(self.list_head(
                if repo.operation.is_some() {
                    "Resolve conflicts".to_owned()
                } else {
                    plural(repo.files.entries.len(), "changed file", "changed files")
                },
                if repo.operation.is_some() {
                    format!("{} unresolved", repo.files.conflict_count)
                } else {
                    format!("{} staged", grouped_count(staged_count))
                },
                format!("Filter {}", self.page.label()),
                cx,
            ))
            .child(files)
            .child(
                column()
                    .id("commit-composer")
                    .flex_shrink_0()
                    .bg(cx.theme().muted)
                    .border_t_1()
                    .border_color(rule(cx))
                    .when(short, |c| {
                        c.max_h(viewport.height * if expanded { 0.47 } else { 0.40 })
                    })
                    .overflow_y_scrollbar()
                    .h_auto()
                    .child(commit),
            );
        div().flex().flex_1().min_h_0().child(pane).child(
            column()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(self.change_details(repo, narrow, window, cx)),
        )
    }

    /// The bisect search as a strip on the History page: what is being asked of the user, then
    /// the answers. While the bad end has no good one yet, the list itself picks the good one.
    pub(crate) fn bisect_banner(&self, repo: &git::Snapshot, cx: &mut Context<Self>) -> Div {
        let abort = self.action(
            "bisect-abort",
            "Abort search",
            false,
            false,
            cx,
            |app, w, cx| app.bisect_abort(w, cx),
        );
        let strip = row()
            .flex_wrap()
            .px_5()
            .py_2()
            .gap_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted);
        if let Some(bad) = &self.bisect_bad {
            return strip
                .child(readable(
                    "bisect-picking",
                    format!(
                        "Bisecting: this walk starts at {}. Click the last commit that worked.",
                        repo.commits
                            .iter()
                            .find(|c| c.id == *bad)
                            .map(|c| c.subject.clone())
                            .unwrap_or_else(|| bad.chars().take(12).collect()),
                    ),
                ))
                .child(div().flex_1())
                .child(abort);
        }
        let tested = repo
            .commits
            .first()
            .map(|c| c.subject.clone())
            .unwrap_or_default();
        strip
            .child(div().font_weight(FontWeight::SEMIBOLD).child(readable(
                "bisect-testing",
                format!("Testing {tested}"),
            )))
            .child(caption("Does it work here?", cx))
            .child(div().flex_1())
            .children([
                self.action("bisect-good", "Works here", true, false, cx, |app, w, cx| {
                    app.bisect_mark(true, w, cx)
                }),
                self.action("bisect-bad", "Broken here", false, false, cx, |app, w, cx| {
                    app.bisect_mark(false, w, cx)
                }),
                abort,
            ])
    }

    pub(crate) fn operation_actions(
        &self,
        operation: &str,
        repo: &git::Snapshot,
        cx: &mut Context<Self>,
    ) -> Div {
        let command = operation.to_lowercase();
        let cont = command.clone();
        // A bisect has no --continue of its own: its steps are good, bad and reset.
        if operation == "Bisect" {
            return row().child(self.git_button(
                "abort",
                "End bisect",
                vec!["bisect".into(), "reset".into()],
                Some("End the bisect without a culprit and return to your branch?"),
                cx,
            ));
        }
        let mut actions = row()
            .flex_wrap()
            .child(self.git_button(
                "abort",
                "Abort",
                vec![command.clone(), "--abort".into()],
                Some("Abort the current Git operation?"),
                cx,
            ))
            .child(self.action(
                "continue",
                "Continue",
                true,
                repo.files.conflict_count != 0,
                cx,
                move |app, w, cx| {
                    let cont = cont.clone();
                    app.mutate("Continuing…", w, cx, move |root| {
                        git::git(root, &["-c", "core.editor=true", &cont, "--continue"])
                    });
                },
            ));
        if operation != "Merge" {
            actions = actions.child(self.git_button(
                "skip",
                "Skip",
                vec![command, "--skip".into()],
                Some("Skip the current commit?"),
                cx,
            ));
        }
        actions
    }

    /// Where the open change is headed: the last commits on this branch, then the commit
    /// being staged. A filled stop has reached the remote.
    pub(crate) fn tracking_strip(&self, repo: &git::Snapshot, narrow: bool, cx: &App) -> Div {
        let theme = cx.theme();
        let ink = theme.muted_foreground;
        let stop = |filled: bool, color: Hsla| {
            div()
                .size(px(10.))
                .flex_shrink_0()
                .rounded_full()
                .border_2()
                .border_color(color)
                .when(filled, |d| d.bg(color))
        };
        let mut strip = row()
            .h(px(36.))
            .flex_shrink_0()
            .px_5()
            .gap_2()
            .bg(theme.muted)
            .text_color(theme.muted_foreground)
            .text_size(px(13.))
            .overflow_hidden();
        for commit in repo
            .commits
            .iter()
            .take(if narrow { 1 } else { 2 })
            .rev()
        {
            let local = repo.unpushed.contains(&commit.id);
            strip = strip
                .child(stop(!local, ink))
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(px(12.))
                        .child(commit.short.clone()),
                )
                .child(div().flex_1().min_w_0().one_line().child(if local {
                    format!("{} · not pushed", commit.subject)
                } else {
                    commit.subject.clone()
                }))
                .child(div().w(px(24.)).h(px(1.)).flex_shrink_0().bg(ink.opacity(0.6)));
        }
        let staged = repo.files.staged_count;
        let next = if let Some(operation) = repo.operation {
            format!("{operation} in progress")
        } else if staged > 0 {
            format!("{} staged, not committed", plural(staged, "file", "files"))
        } else if repo.files.entries.is_empty() {
            "no changes".to_owned()
        } else {
            "nothing staged yet".to_owned()
        };
        strip
            .child(stop(false, theme.primary))
            .child(
                div()
                    .flex_shrink_0()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.foreground)
                    .child("Next"),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_color(theme.foreground)
                    .child(readable("next-commit", next)),
            )
    }

    /// A transfer on its way. Until Git says how far along it is, a block travels the track
    /// at a steady pace; after that the fill eases to each new figure. With motion reduced,
    /// only a reported figure shows, and it does not ease.
    pub(crate) fn transfer_meter(&self, cx: &App) -> Option<Div> {
        let meter = self.meter.as_ref().filter(|_| self.busy)?;
        if meter.still && meter.fill.is_none() {
            return None;
        }
        let track = div()
            .flex_shrink_0()
            .relative()
            .overflow_hidden()
            .w(px(160.))
            .h(px(4.))
            .bg(cx.theme().border);
        let ink = div().h_full().bg(cx.theme().foreground);
        let Some((from, to, since)) = meter.fill else {
            const BLOCK: f32 = 0.3;
            let pass = Meter::TRAVEL.as_millis();
            let along = (meter.started.elapsed().as_millis() % pass) as f32 / pass as f32;
            let left = relative(along * (1. + BLOCK) - BLOCK);
            return Some(track.child(ink.absolute().top_0().left(left).w(relative(BLOCK))));
        };
        // Both ends come from the watcher, which is at most a moment behind the text beside
        // the meter; mixing in the newer figure would start an ease from behind the fill.
        let (from, to) = (f32::from(from) / 100., f32::from(to) / 100.);
        let along = if meter.still || from >= to {
            1.
        } else {
            (since.elapsed().as_secs_f32() / Meter::EASE.as_secs_f32()).min(1.)
        };
        // Fast at first, then settling: the figure is already true when the ease starts.
        let eased = 1. - (1. - along).powi(5);
        Some(track.child(ink.w(relative(from + (to - from) * eased))))
    }

    /// One of the three conflict panes: the current side, the incoming side or the working
    /// copy. Only the rows in view are built, so a long file costs no more than a short one.
    pub(crate) fn conflict_pane(&self, pane: usize, cx: &mut Context<Self>) -> Div {
        const BARS: [&str; 3] = ["conflict-current-bar", "conflict-incoming-bar", "conflict-working-bar"];
        let frame = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .font_family(cx.theme().mono_font_family.clone());
        let Some(lists) = &self.details.conflict_lists else {
            return frame;
        };
        let render = cx.processor(move |app, ix: usize, _, cx| {
            app.conflict_row(pane, ix, cx).w_full().into_any_element()
        });
        frame
            .child(list(lists[pane].clone(), render).size_full())
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .child(Scrollbar::vertical(&lists[pane]).id(BARS[pane])),
            )
    }

    /// A line of a conflict pane. In the working copy, conflict regions sit on grey and their
    /// marker lines are bold, so what is still to resolve stands out from the code around it.
    pub(crate) fn conflict_row(&self, pane: usize, ix: usize, cx: &App) -> Div {
        let row = |line: &str| diff_row(format!(" {line}"), &[Some(ix as u32 + 1)], cx);
        if pane < 2 {
            let Some((ours, theirs)) = &self.details.conflict else {
                return div();
            };
            return row([ours, theirs][pane].lines().nth(ix).unwrap_or_default());
        }
        let mut inside = false;
        for (index, line) in self.details.working.text.lines().enumerate() {
            // Outside a conflict, a line of seven "=" is the file's own text.
            let marker = git::conflict_marker(line).filter(|mark| inside || *mark == '<');
            if index == ix {
                return if marker.is_some() {
                    row(line).bg(cx.theme().accent).font_weight(FontWeight::SEMIBOLD)
                } else if inside {
                    row(line).bg(cx.theme().muted)
                } else {
                    row(line)
                };
            }
            match marker {
                Some('<') => inside = true,
                Some('>') => inside = false,
                _ => {}
            }
        }
        div()
    }

    pub(crate) fn change_details(
        &self,
        repo: &git::Snapshot,
        narrow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some((file, staged)) = &self.current_file else {
            if repo.files.entries.is_empty() {
                return column()
                    .flex_1()
                    .child(self.tracking_strip(repo, narrow, cx))
                    .child(
                        column()
                            .flex_1()
                            .justify_center()
                            .items_center()
                            .gap_3()
                            .p_6()
                            .child(
                                div()
                                    .size(px(44.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(12.))
                                    .bg(cx.theme().primary)
                                    .child(icons::glyph(
                                        icons::Glyph::Check,
                                        cx.theme().primary_foreground,
                                    )),
                            )
                            .child(heading("No local changes"))
                            .child(caption(
                                "Edits you make in this folder will appear here.",
                                cx,
                            ))
                            .child(self.action(
                                "clean-history",
                                "View commit history",
                                false,
                                false,
                                cx,
                                |app, w, cx| app.navigate(Page::History, w, cx),
                            )),
                    );
            }
            return column()
                .flex_1()
                .child(self.tracking_strip(repo, narrow, cx))
                .child(empty(
                    "Review changes",
                    "Select a changed file to review its diff.",
                    cx,
                ));
        };
        let file = file.clone();
        let staged = *staged;
        let whitespace_file = file.clone();
        let status = if staged { file.index } else { file.work_tree };
        let (folder, filename) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
        let one_sided = self.details.patch.binary || matches!(status, 'A' | 'D' | '?');
        let split = !one_sided
            && if narrow {
                self.compact_split
            } else {
                self.split
            };
        let lines = repo
            .files
            .entries
            .iter()
            .position(|entry| entry.path == file.path)
            .and_then(|index| repo.files.lines(git::FileRow { index, staged }));
        // gpui reports the width of text that can truncate differently from one layout pass to
        // the next, so a toolbar that wrapped on it was given the height of one row and drawn
        // on two. The path is measured here and its width is handed to the layout as given.
        let measure = |text: String| {
            let run = TextRun {
                len: text.len(),
                font: Font {
                    weight: FontWeight::SEMIBOLD,
                    ..font(DISPLAY)
                },
                color: cx.theme().foreground,
                background_color: None,
                underline: None,
                strikethrough: None,
            };
            let size = scaled(if narrow { 20. } else { 24. }, cx);
            let line = window.text_system().shape_line(text.into(), size, &[run], None);
            line.width.ceil()
        };
        let folder_width = if folder.is_empty() {
            gpui::px(0.)
        } else {
            measure(format!("{folder}/"))
        };
        let title_width = folder_width + measure(filename.to_owned());
        let mut toolbar = row()
            .flex_wrap()
            .flex_shrink_0()
            .min_h(px(if narrow { 48. } else { 56. }))
            .px_5()
            .py_2()
            .gap_x_3()
            .gap_y_1()
            .child(
                row()
                    .gap_0()
                    .min_w_0()
                    .flex_basis(title_width)
                    .font_family(DISPLAY)
                    .text_size(px(if narrow { 20. } else { 24. }))
                    .line_height(px(if narrow { 24. } else { 28. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(!folder.is_empty(), |path| {
                        path.child(
                            div()
                                .min_w_0()
                                .flex_basis(folder_width)
                                .one_line()
                                .text_color(cx.theme().muted_foreground)
                                .child(format!("{folder}/")),
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .one_line()
                            .child(readable("selected-filename", filename.to_owned())),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .flex_shrink_0()
                    .child(status_box(
                        if file.has_conflict() { 'U' } else { status },
                        cx,
                    ))
                    .child(caption(
                        match (status, staged) {
                            _ if file.has_conflict() => "Conflict",
                            ('D', true) => "Staged deletion",
                            ('D', false) => "Deleted file",
                            ('A', true) => "Staged addition",
                            ('?', _) => "Untracked file",
                            (_, true) => "Staged changes",
                            _ => "Working tree changes",
                        },
                        cx,
                    ))
                    .children(lines.map(|lines| line_counts(lines, false, cx))),
            )
            .child(div().flex_1())
            .when(!one_sided && !file.has_conflict(), |bar| {
                bar.child(self.split_toggle(split, narrow, cx))
            })
            .when(!file.has_conflict(), |bar| {
                bar.child(
                    self.action(
                        "whitespace",
                        if self.whitespace {
                            "Show whitespace"
                        } else {
                            "Ignore whitespace"
                        },
                        false,
                        false,
                        cx,
                        move |app, w, cx| {
                            app.whitespace = !app.whitespace;
                            app.select_file(whitespace_file.clone(), staged, w, cx);
                        },
                    )
                    .ghost(),
                )
            })
            .when(!one_sided && !file.has_conflict(), |bar| {
                let file = file.clone();
                bar.child(
                    self.action("whole-file", self.context_label(), false, false, cx, move |app, w, cx| {
                        app.whole_file = !app.whole_file;
                        app.select_file(file.clone(), staged, w, cx);
                    })
                    .ghost(),
                )
            })
            .child(self.menu("file-actions", "File actions", cx, || {
                let count = self.group_size(&file.path, staged);
                let skip_blame = self
                    .root()
                    .is_some_and(|root| root.join(git::BLAME_IGNORE).is_file());
                file_menu(&file, staged, count, &self.editors, skip_blame)
            }));
        if self.details.title.is_empty() {
            toolbar = toolbar.child(self.action("load-diff", "Load diff", false, false, cx, {
                let file = file.clone();
                move |app, w, cx| app.select_file(file.clone(), staged, w, cx)
            }));
        }
        if file.has_conflict() {
            let path = file.path.clone();
            let mark = path.clone();
            toolbar = toolbar
                .child(self.action(
                    "mark-resolved",
                    "Mark resolved",
                    true,
                    false,
                    cx,
                    move |app, w, cx| app.mark_resolved(mark.clone(), w, cx),
                ))
                .child(self.action(
                    "reveal-conflict",
                    if self.editors.is_empty() {
                        "Open file"
                    } else {
                        "Open in editor"
                    },
                    false,
                    false,
                    cx,
                    move |app, w, cx| {
                        let path = path.clone();
                        if !app.editors.is_empty()
                            && let Some(root) = app.root()
                        {
                            app.launch_editor(None, root.join(&path), w, cx);
                            return;
                        }
                        app.external("Opening file…", w, cx, move |root| {
                            open_local(&root.join(path))
                        });
                    },
                ));
            if self.claude_key {
                let path = file.path.clone();
                toolbar = toolbar.child(self.action(
                    "suggest-resolution",
                    "Resolve with Claude",
                    false,
                    false,
                    cx,
                    move |app, w, cx| app.suggest_resolution(path.clone(), w, cx),
                ));
            }
        }
        if self.details.conflict.is_some() {
            let rebasing = self.repo.as_ref().and_then(|repo| repo.operation) == Some("Rebase");
            let sides = [
                (
                    "conflict-current",
                    if rebasing {
                        "Rebase target"
                    } else {
                        "Current branch"
                    },
                ),
                (
                    "conflict-incoming",
                    if rebasing {
                        "Replayed commit"
                    } else {
                        "Incoming changes"
                    },
                ),
            ];
            return column()
                .flex_1()
                .min_w_0()
                .child(toolbar)
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .children(sides.into_iter().map(|(id, label)| {
                            column()
                        .w_1_2()
                        .min_w_0()
                        .min_h_0()
                        .border_r_1()
                        .border_color(cx.theme().border)
                        .child(
                            // The label sits on the strip's centre line beside a 26px button.
                            row().bg(cx.theme().muted).flex_wrap()
                                .justify_between()
                                .py_1()
                                .pr_2()
                                .child(section(label, cx).py_0())
                                .child({
                                    let incoming = id != "conflict-current";
                                    let path = file.path.clone();
                                    self.action(
                                        id,
                                        if incoming {
                                            "Use incoming side"
                                        } else {
                                            "Use this side"
                                        },
                                        false,
                                        false,
                                        cx,
                                        move |app, w, cx| {
                                            let path = path.clone();
                                            app.ask(
                                                if incoming {
                                                    "Replace the file with the incoming version?"
                                                } else {
                                                    "Replace the file with this side's version?"
                                                },
                                                "Edits you made to it are lost. If that side deleted the file, the file is removed.",
                                                "Replace",
                                                w,
                                                cx,
                                                move |app, w, cx| {
                                                    app.mutate("Resolving the file…", w, cx, move |root| {
                                                        git::take_side(root, &path, incoming)
                                                    })
                                                },
                                            );
                                        },
                                    )
                                    .small()
                                    .h(px(26.))
                                }),
                        )
                        .child(self.conflict_pane(usize::from(id != "conflict-current"), cx))
                        })),
                )
                .child(
                    column()
                        .h(relative(0.32))
                        .min_h(px(95.))
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(section(
                            match self.details.working.conflicts {
                                0 => "Working copy · no conflicts left".to_owned(),
                                1 => "Working copy · 1 conflict left".to_owned(),
                                n => format!("Working copy · {n} conflicts left"),
                            },
                            cx,
                        ))
                        .child(self.conflict_pane(2, cx))
                        .children(
                            if self.details.working.truncated {
                                Some("This is the start of the file. Open the file to see the rest.")
                            } else if self.details.working.text.is_empty() {
                                Some("The file is not in the working tree.")
                            } else {
                                None
                            }
                            .map(|note| caption(note, cx).px_3().pb_2()),
                        ),
                );
        }
        let labels = if staged {
            ["Last commit", "Staged version"]
        } else {
            ["Staged version", "Working copy"]
        };
        let header = side_labels(labels, cx);
        column()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(toolbar)
            .child(self.tracking_strip(repo, narrow, cx))
            .child(
                column()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(split, |panel| panel.child(header))
                    .child(self.patch_view(
                        "change-patch",
                        split,
                        !staged && file.index != '?' && !file.has_conflict() && !self.whitespace,
                        cx,
                    )),
            )
    }

    /// What the button that widens or narrows a diff says it will do.
    pub(crate) fn context_label(&self) -> &'static str {
        if self.whole_file {
            "Show changes only"
        } else {
            "Show whole file"
        }
    }

    /// The choice between one column of changes and the two versions side by side. A wide
    /// window and a narrow one each keep their own choice.
    pub(crate) fn split_toggle(&self, split: bool, narrow: bool, cx: &mut Context<Self>) -> Div {
        let view = |label: &'static str, on: bool, cx: &mut Context<Self>| {
            self.action(
                label.to_lowercase(),
                label,
                false,
                false,
                cx,
                move |app, _, cx| {
                    if narrow {
                        app.compact_split = on;
                    } else {
                        app.split = on;
                    }
                    cx.notify();
                },
            )
            .map(|b| list_style(b, split == on, cx))
            .selection(split == on)
            .rounded(px(0.))
            .h(px(32.))
        };
        segmented(cx)
            .child(view("Unified", false, cx))
            .child(view("Split", true, cx))
    }

    /// The choice of how a changed picture is shown.
    pub(crate) fn image_toggle(&self, cx: &mut Context<Self>) -> Div {
        let view = |label: &'static str, view: ImageView, cx: &mut Context<Self>| {
            let on = self.image_view == view;
            self.action(format!("image-{label}"), label, false, false, cx, move |app, _, cx| {
                app.show_image_view(view, cx)
            })
            .map(|b| list_style(b, on, cx))
            .selection(on)
            .rounded(px(0.))
            .h(px(32.))
        };
        row().child(
            segmented(cx)
                .child(view("Side by side", ImageView::Sides, cx))
                .child(view("Swipe", ImageView::Swipe, cx))
                .child(view("Onion skin", ImageView::Onion, cx))
                .child(view("Difference", ImageView::Difference, cx)),
        )
    }

    /// Both versions of a changed picture in one frame: wiped, faded or compared.
    pub(crate) fn image_overlay(&self, cx: &mut Context<Self>) -> Div {
        let [Some(before), Some(after)] = self.details.images.clone() else {
            return div();
        };
        // The frame fits the larger picture, at most 640 by 420, and both are drawn to fit it.
        let (width, height) =
            self.details.sizes.iter().flatten().fold((1, 1), |(w, h), (x, y)| (w.max(*x), h.max(*y)));
        let scale = (420. / height as f32).min(640. / width as f32).min(1.);
        let (width, height) = (width as f32 * scale, height as f32 * scale);
        let frame = div()
            .relative()
            .w(px(width))
            .max_w_full()
            .h(px(height))
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().muted);
        let drawn = |picture: std::sync::Arc<Image>| {
            img(picture).absolute().top_0().left_0().size_full().object_fit(ObjectFit::Contain)
        };
        let share = match self.image_slider.read(cx).value().end() / 100. {
            share if share.is_finite() => share.clamp(0., 1.),
            _ => 0.5,
        };
        let slider = |label: &'static str, cx: &mut Context<Self>| {
            column()
                .gap_1()
                .w(px(width))
                .max_w_full()
                .child(Slider::new(&self.image_slider).horizontal().accessibility_label(label))
                .child(row().justify_between().child(caption("Before", cx)).child(caption("After", cx)))
        };
        match self.image_view {
            ImageView::Swipe => {
                // The new picture is drawn at the frame's size inside a share of it.
                let wiped = (share > 0.).then(|| {
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h_full()
                        .w(relative(share))
                        .overflow_hidden()
                        .border_r_2()
                        .border_color(cx.theme().foreground)
                        .child(drawn(after).w(relative(1. / share)))
                });
                column()
                    .gap_2()
                    .child(frame.child(drawn(before)).children(wiped))
                    .child(slider("How much of the new picture is shown", cx))
            }
            ImageView::Onion => column()
                .gap_2()
                .child(frame.child(drawn(before)).child(drawn(after).opacity(share)))
                .child(slider("How strongly the new picture is shown", cx)),
            _ => {
                let shown = match &self.details.difference {
                    Some(difference) => frame.child(drawn(difference.clone())),
                    None => frame.child(div().p_3().child(caption("Comparing the pictures…", cx))),
                };
                column()
                    .gap_2()
                    .child(caption("Black where the pictures agree; the brighter, the more they differ.", cx))
                    .child(shown)
            }
        }
    }

    pub(crate) fn patch_view(
        &self,
        key: &'static str,
        split: bool,
        stage: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let index = &self.details.patch;
        let mut pane = column()
            .id(key)
            .flex_1()
            .min_h_0()
            .font_family(cx.theme().mono_font_family.clone());
        if index.binary {
            pane = pane.font_family(cx.theme().font_family.clone()).p_5();
            let [before, after] = &self.details.images;
            if before.is_some() || after.is_some() {
                let both = before.is_some() && after.is_some();
                let toggle = both.then(|| self.image_toggle(cx));
                let side = |label: &str, picture: &Option<std::sync::Arc<Image>>| {
                    let picture = picture.clone()?;
                    let size = plural(picture.bytes.len(), "byte", "bytes");
                    let missing =
                        || div().child("This picture could not be drawn.").into_any_element();
                    Some(
                        column()
                            .flex_1()
                            .min_w(px(220.))
                            .gap_2()
                            .child(caption(format!("{label} \u{b7} {size}"), cx))
                            .child(
                                div()
                                    .flex()
                                    .justify_center()
                                    .p_3()
                                    .border_1()
                                    .border_color(cx.theme().border)
                                    .bg(cx.theme().muted)
                                    .child(
                                        img(picture)
                                            .max_w_full()
                                            .max_h(px(420.))
                                            .with_fallback(missing),
                                    ),
                            ),
                    )
                };
                if !both || self.image_view == ImageView::Sides {
                    return pane.overflow_y_scroll().gap_3().children(toggle).child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_start()
                            .gap_4()
                            .children(side(if both { "Before" } else { "Deleted" }, before))
                            .children(side(if both { "After" } else { "Added" }, after)),
                    );
                }
                return pane.overflow_y_scroll().gap_3().children(toggle).child(self.image_overlay(cx));
            }
            return pane
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(readable("binary-file", "Binary file")),
                )
                .child(caption(
                    "Git can track this file, but it has no line-by-line preview.",
                    cx,
                ));
        }
        if let Some(state) = &index.lists {
            let render = cx.processor(move |app, ix: usize, _, cx| {
                app.patch_row(ix, split, stage, cx)
                    .w_full()
                    .into_any_element()
            });
            let mode = usize::from(split);
            let font_id = cx
                .text_system()
                .resolve_font(&font(cx.theme().mono_font_family.clone()));
            let advance = cx
                .text_system()
                .advance(font_id, scaled(CODE_SIZE, cx), '0')
                .map(|s| s.width)
                .unwrap_or(scaled(9., cx));
            let single_gutter = key == "change-patch"
                && self.current_file.as_ref().is_some_and(|(f, staged)| {
                    matches!(if *staged { f.index } else { f.work_tree }, 'A' | 'D' | '?')
                });
            let gutters = if split || single_gutter { 1. } else { 2. };
            let side_width = advance * index.longest_columns as f32
                + scaled(32. + 51. * gutters + if stage { 24. } else { 0. }, cx);
            let width = if split { gpui::px(0.) } else { side_width };
            let x = &index.horizontal[mode];
            pane = pane.child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("diff-horizontal")
                            .flex()
                            .size_full()
                            .overflow_x_scroll()
                            .track_scroll(x)
                            .child(
                                div()
                                    .flex_none()
                                    .w(width)
                                    .min_w_full()
                                    .h_full()
                                    .pr_3()
                                    .pb_3()
                                    .child(list(state[mode].clone(), render).size_full()),
                            ),
                    )
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .child(Scrollbar::vertical(&state[mode]).id("diff-vertical-bar"))
                            .child(Scrollbar::horizontal(x).id("diff-horizontal-bar")),
                    ),
            );
        } else if !index.truncated {
            pane = pane.child(section(
                if self.busy {
                    "Loading…"
                } else {
                    "No diff to display."
                },
                cx,
            ));
        }
        if index.truncated {
            pane = pane.child(caption(
                if key == "change-patch" && stage {
                    "Preview limited. Stage the whole file to include the remaining changes."
                } else {
                    "Preview limited to 2,500 lines or 1 MiB."
                },
                cx,
            ));
        }
        pane
    }

    pub(crate) fn patch_row(&self, ix: usize, split: bool, stage: bool, cx: &mut Context<Self>) -> Div {
        let index = &self.details.patch;
        let text = &self.details.text;
        let (left, right) = if split {
            index.pairs[ix]
        } else {
            (Some(ix + index.first_visible), None)
        };
        let first = left.or(right).unwrap();
        let source = self.details.text.clone();
        let line = &index.lines[first];
        let line_text = |i: usize| {
            text[index.lines[i].bytes.clone()]
                .trim_end_matches('\n')
                .trim_end_matches('\r')
        };
        let Some(h) = line.hunk else {
            return diff_row(line_text(first).to_owned(), &[], cx);
        };
        let hunk = &index.hunks[h];
        let can_stage =
            stage && index.single_file && !(index.truncated && h + 1 == index.hunks.len());
        if first == hunk.start {
            return row()
                .min_h(px(32.))
                .px_3()
                .border_t_1()
                .border_color(rule(cx))
                .font_family(cx.theme().font_family.clone())
                .child(
                    div()
                        .flex_1()
                        .one_line()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(12.))
                        .text_color(cx.theme().muted_foreground)
                        .child(line_text(first).to_owned()),
                )
                .when(can_stage, |r| {
                    let discarded = source.clone();
                    r.child(
                        self.action(
                            format!("discard-hunk-{h}"),
                            "Discard hunk",
                            false,
                            false,
                            cx,
                            move |app, w, cx| app.discard_selection(&discarded, h, None, w, cx),
                        )
                        .ghost()
                        .small()
                        .h(px(24.)),
                    )
                    .child(
                        self.action(
                            format!("hunk-{h}"),
                            "Stage hunk",
                            false,
                            false,
                            cx,
                            move |app, w, cx| app.stage_selection(&source, h, None, w, cx),
                        )
                        .small()
                        .h(px(24.)),
                    )
                });
        }
        // `side` is the old file or the new one; unless given, a removed line is the old file's.
        let cell = |i: usize, other: Option<usize>, gutters: &[Option<u32>], side: Option<usize>| {
            let line = line_text(i);
            let side = side.unwrap_or(usize::from(!line.starts_with('-')));
            let content = diff_row_pair(
                line.to_owned(),
                gutters,
                other.filter(|other| *other != i).map(line_text),
                index.lines[i].language,
                index.lines[i].open[side],
                cx,
            );
            if !can_stage {
                return content;
            }
            if !line.starts_with(['+', '-']) {
                return row()
                    .gap_0()
                    .child(div().w(px(24.)).flex_shrink_0())
                    .child(div().flex_1().min_w_0().child(content));
            }
            let offset = i - hunk.start - 1;
            let source = source.clone();
            let discarded = source.clone();
            let view = cx.weak_entity();
            let line_row = row()
                .gap_0()
                .bg(diff_colors(line.chars().next().unwrap(), cx).0)
                .child(
                    Button::new(format!("line-{}-{h}-{offset}", self.details.title))
                        .ghost()
                        .p_0()
                        .w(px(24.))
                        .h(px(CODE_ROW))
                        .disabled(self.busy)
                        .tooltip(if line.starts_with('-') {
                            format!(
                                "Stage removed line {}",
                                index.lines[i].old.unwrap_or_default()
                            )
                        } else {
                            format!(
                                "Stage added line {}",
                                index.lines[i].new.unwrap_or_default()
                            )
                        })
                        .child(
                            div()
                                .size(px(12.))
                                .border_1()
                                .border_color(cx.theme().foreground)
                                .bg(cx.theme().background)
                                .rounded(px(2.)),
                        )
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.stage_selection(&source, h, Some(offset), w, cx)
                        })),
                )
                .child(div().flex_1().min_w_0().child(content));
            // A right-click undoes just this line in the file, as GitHub Desktop's does.
            div().child(
                div()
                    .id(SharedString::from(format!("line-menu-{h}-{offset}")))
                    .child(line_row)
                    .context_menu(move |menu, _, _| {
                        let discarded = discarded.clone();
                        popup(
                            menu,
                            &view,
                            vec![entry("Discard this line", move |app, w, cx| {
                                app.discard_selection(&discarded, h, Some(offset), w, cx)
                            })],
                        )
                    }),
            )
        };
        if !split {
            if let Some((file, staged)) = &self.current_file {
                match if *staged { file.index } else { file.work_tree } {
                    'D' => return cell(first, None, &[line.old], None),
                    'A' | '?' => return cell(first, None, &[line.new], None),
                    _ => {}
                }
            }
            return cell(first, None, &[line.old, line.new], None);
        }
        let mut r = div().flex();
        for (side, (source, other)) in [(left, right), (right, left)].into_iter().enumerate() {
            let mut half = div().w_1_2().min_w_0().when(side == 0, |d| {
                d.border_r_1().border_color(cx.theme().border)
            });
            if let Some(i) = source {
                half = half.child(cell(
                    i,
                    other,
                    &[if side == 0 {
                        index.lines[i].old
                    } else {
                        index.lines[i].new
                    }],
                    Some(side),
                ));
            }
            r = r.child(half);
        }
        r
    }

    /// The patch for a hunk or one of its lines, if the diff on screen is still the one clicked.
    pub(crate) fn selection_patch(
        &mut self,
        source: &std::rc::Rc<str>,
        h: usize,
        offset: Option<usize>,
        discard: bool,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let (file, false) = self.current_file.as_ref()? else {
            return None;
        };
        if !std::rc::Rc::ptr_eq(source, &self.details.text)
            || self.busy
            || file.path != self.details.title
            || self.whitespace
        {
            return None;
        }
        let patch = self
            .details
            .patch
            .stage_patch(&self.details.text, h, offset, discard);
        if patch.is_none() {
            self.report(
                "This selection needs more patch context. Use the whole file instead.",
                true,
                cx,
            );
        }
        patch
    }

    pub(crate) fn stage_selection(
        &mut self,
        source: &std::rc::Rc<str>,
        h: usize,
        offset: Option<usize>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(patch) = self.selection_patch(source, h, offset, false, cx) {
            self.mutate("Staging changes…", w, cx, move |root| {
                git::stage_patch(root, &patch)
            });
        }
    }

    /// Asks, then undoes a hunk or one line of it in the file on disk.
    pub(crate) fn discard_selection(
        &mut self,
        source: &std::rc::Rc<str>,
        h: usize,
        offset: Option<usize>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(patch) = self.selection_patch(source, h, offset, true, cx) {
            let (question, detail) = match offset {
                None => ("Discard this hunk?", "These unstaged lines will be permanently removed from the file."),
                Some(_) => ("Discard this line?", "This unstaged change will be permanently undone in the file."),
            };
            self.ask(question, detail, "Discard", w, cx, move |app, w, cx| {
                app.mutate("Discarding…", w, cx, move |root| git::discard_patch(root, &patch))
            });
        }
    }

    /// Suggestions for the `:emoji:`, `@mention` or `#issue` being typed in the commit field
    /// last used, and fixes for the words the spell checker does not know.
    pub(crate) fn compose_help(&self, cx: &mut Context<Self>) -> Option<Div> {
        let description = self.composing_description;
        let (text, cursor) = if description {
            let field = self.description.read(cx);
            (field.value().to_string(), field.cursor())
        } else {
            let field = self.message.read(cx);
            (field.value().to_string(), field.cursor())
        };
        let mut buttons = Vec::new();
        let loaded = self.github_slug().is_some_and(|slug| slug == self.helpers.slug);
        if let Some((start, sign, query)) = compose::token(&text, cursor).filter(|_| loaded) {
            let was = text[start..cursor].to_owned();
            for (index, (label, put)) in compose::suggest(sign, query, &self.helpers).into_iter().enumerate() {
                let was = was.clone();
                buttons.push(
                    self.action(format!("suggest-{index}"), label, false, false, cx, move |app, window, cx| {
                        app.put(description, start..cursor, &was, &put, window, cx)
                    })
                    .small(),
                );
            }
        }
        // A fix applies only while its word is still where it was found.
        let summary = self.message.read(cx).value().to_string();
        let body = self.description.read(cx).value().to_string();
        let current = self.spelling.iter().filter(|(description, word)| {
            let text = if *description { &body } else { &summary };
            text.get(word.range.clone()) == Some(word.word.as_str())
        });
        let mut unknown = Vec::new();
        for (index, (description, word)) in current.take(4).enumerate() {
            let Some(fix) = word.suggestions.first() else {
                unknown.push(word.word.clone());
                continue;
            };
            let (description, range, was, fix) = (*description, word.range.clone(), word.word.clone(), fix.clone());
            buttons.push(
                self.action(format!("spelling-{index}"), format!("{was} → {fix}"), false, false, cx, move |app, window, cx| {
                    app.put(description, range.clone(), &was, &fix, window, cx)
                })
                .small(),
            );
        }
        if buttons.is_empty() && unknown.is_empty() {
            return None;
        }
        Some(
            row()
                .flex_wrap()
                .children(buttons)
                .when(!unknown.is_empty(), |row| {
                    row.child(caption(format!("Not in the dictionary: {}", unknown.join(", ")), cx))
                }),
        )
    }

    /// The misspelled words of the summary, or of the description, still where they were found.
    pub(crate) fn misspellings(&self, description: bool, cx: &App) -> Vec<compose::Misspelling> {
        let text = if description {
            self.description.read(cx).value()
        } else {
            self.message.read(cx).value()
        };
        self.spelling
            .iter()
            .filter(|(field, word)| *field == description && text.get(word.range.clone()) == Some(word.word.as_str()))
            .map(|(_, word)| word.clone())
            .collect()
    }

    /// Wavy lines under the misspelled words of the summary or the description, drawn over
    /// the field once it has laid out its text.
    pub(crate) fn underlines(&self, description: bool, cx: &App) -> impl IntoElement {
        let words: Vec<_> = self.misspellings(description, cx).into_iter().map(|word| word.range).collect();
        let color = cx.theme().danger;
        let (summary, body) = (self.message.clone(), self.description.clone());
        // Where a range of the field's text is drawn, and the part of the field that shows text.
        macro_rules! locate {
            ($field:expr, $range:expr, $window:expr, $cx:expr) => {
                $field.update($cx, |input, cx| {
                    let utf16 = {
                        let text = input.value();
                        let count = |at: usize| text.get(..at).map(|before| before.encode_utf16().count());
                        count($range.start)?..count($range.end)?
                    };
                    let shown = input.text_bounds()?;
                    Some((input.bounds_for_range(utf16, shown, $window, cx)?, input.input_bounds()))
                })
            };
        }
        canvas(
            |_, _, _| (),
            move |_, _, window, cx| {
                for range in &words {
                    let found = if description {
                        locate!(body, range, window, cx)
                    } else {
                        locate!(summary, range, window, cx)
                    };
                    let Some((word, shown)) = found else {
                        continue;
                    };
                    let style = UnderlineStyle { thickness: gpui::px(1.), color: Some(color), wavy: true };
                    // A word scrolled out of the field is not marked.
                    window.with_content_mask(Some(ContentMask { bounds: shown }), |window| {
                        window.paint_underline(
                            gpui::point(word.left(), word.bottom() - gpui::px(3.)),
                            word.size.width,
                            &style,
                        )
                    });
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    pub(crate) fn fix_spelling(&mut self, fix: &FixSpelling, window: &mut Window, cx: &mut Context<Self>) {
        let range = fix.start..fix.start + fix.word.len();
        self.put(fix.description, range, &fix.word, &fix.fix, window, cx)
    }

    /// The right-click menu of the summary or the description: the fixes for a misspelled
    /// word clicked on, then the field's usual items, which a menu of GitDesk's own replaces.
    pub(crate) fn spelling_menu(
        &self,
        description: bool,
        cx: &App,
    ) -> impl Fn(gpui_component::native_menu::NativeMenu, &mut Window, &mut App) -> gpui_component::native_menu::NativeMenu + 'static
    {
        let words = self.misspellings(description, cx);
        let (summary, body) = (self.message.clone(), self.description.clone());
        move |mut menu, _, cx| {
            let (clicked, selected) = if description {
                let input = body.read(cx);
                (input.context_menu_offset(), !input.selected_range().is_empty())
            } else {
                let input = summary.read(cx);
                (input.context_menu_offset(), !input.selected_range().is_empty())
            };
            let word = clicked.and_then(|at| words.iter().find(|word| word.range.start <= at && at <= word.range.end));
            if let Some(word) = word {
                for fix in &word.suggestions {
                    let fix = FixSpelling {
                        description,
                        start: word.range.start,
                        word: word.word.clone(),
                        fix: fix.clone(),
                    };
                    menu = menu.menu(fix.fix.clone(), Box::new(fix));
                }
                if word.suggestions.is_empty() {
                    menu = menu.menu_with_disabled("No suggestions", true, Box::new(NoAction));
                }
                menu = menu.separator();
            }
            use gpui_component::input as field;
            menu.menu_with_disabled("Cut", !selected, Box::new(field::Cut))
                .menu_with_disabled("Copy", !selected, Box::new(field::Copy))
                .menu("Paste", Box::new(field::Paste))
                .separator()
                .menu("Select All", Box::new(field::SelectAll))
        }
    }
}
