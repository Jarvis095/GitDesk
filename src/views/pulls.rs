use super::*;

impl GitDesk {

    pub(crate) fn pulls(&self, repo: &git::Snapshot, compact: bool, cx: &mut Context<Self>) -> Div {
        let state = self.pull_requests.as_ref();
        let requests = state.and_then(|result| result.as_ref().ok());
        let listing = requests.is_some_and(|requests| !requests.is_empty());
        // With a list on screen the next step is checking out a branch; without one it is
        // opening a pull request.
        let create = self.action(
            "new-pr",
            "New pull request…",
            !listing,
            false,
            cx,
            |app, w, cx| app.create_pull_request(w, cx),
        );
        let issue = self
            .action(
                "new-issue",
                "New issue…",
                false,
                false,
                cx,
                |app, _, cx| app.view_on_github("/issues/new", cx),
            )
            .ghost();
        let reload = self.action(
            "load-pr",
            "Refresh pull requests",
            false,
            self.pull_task.is_some(),
            cx,
            |app, w, cx| app.load_pulls(w, cx),
        );
        if !listing {
            let has_remote = repo.origin.is_some() || !repo.remote.is_empty();
            let mut content = column().w_full().max_w(px(690.)).p_6().gap_3();
            if !has_remote {
                content = content
                    .child(title("No GitHub remote", compact))
                    .child(caption(
                        "Connect this repository to GitHub to review pull requests.",
                        cx,
                    ))
                    .child(row().child(self.action(
                        "pr-remote",
                        "Set remote URL…",
                        true,
                        false,
                        cx,
                        |app, w, cx| app.open_form(Form::Remote, w, cx),
                    )));
            } else if self.pull_task.is_some() {
                content = content
                    .child(title("Loading pull requests", compact))
                    .child(caption("Looking for open pull requests…", cx));
            } else if let Some(Err(reason)) = state {
                content = content
                    .child(title("Couldn’t load pull requests", compact))
                    .child(
                        div()
                            .text_color(cx.theme().danger)
                            .child(readable("pr-error", reason.clone())),
                    )
                    .child(
                        row().gap_2().child(reload).child(
                            self.action(
                                "pr-account",
                                "Account settings",
                                false,
                                false,
                                cx,
                                |app, w, cx| {
                                    app.settings_tab = SettingsTab::Accounts;
                                    app.navigate(Page::Settings, w, cx);
                                },
                            )
                            .ghost(),
                        ),
                    );
            } else if requests.is_some() {
                content = content
                    .child(title("No open pull requests", compact))
                    .child(caption(
                        "Open one to ask someone to review changes from a branch.",
                        cx,
                    ))
                    .child(
                        row()
                            .flex_wrap()
                            .gap_2()
                            .child(create)
                            .child(issue)
                            .child(reload.ghost()),
                    );
            } else {
                content = content
                    .child(title("Pull requests not loaded", compact))
                    .child(caption(
                        "Load open pull requests to review a branch and its checks.",
                        cx,
                    ))
                    .child(row().child(reload));
            }
            return column().size_full().child(content);
        }
        let requests = requests.expect("nonempty pull request list");
        let query = self.filter.read(cx).value().to_lowercase();
        let mut list = scroller("pr-list");
        let mut visible = 0;
        for pr in requests.iter().filter(|pr| {
            [&pr.number, &pr.title, &pr.head, &pr.base]
                .iter()
                .any(|s| s.to_lowercase().contains(&query))
        }) {
            visible += 1;
            let selection = pr.clone();
            let selected = self
                .pr_selection
                .as_ref()
                .is_some_and(|p| p.number == pr.number);
            let (_, quiet) = row_inks(selected, cx);
            list = list.child(
                div()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        Button::new(format!("pr-{}", pr.number))
                            .named(format!("#{} {}", pr.number, pr.title))
                            .option(selected)
                            .map(|b| list_style(b, selected, cx))
                            .w_full()
                            .h(px(52.))
                            .px_3()
                            .rounded(px(0.))
                            .disabled(self.busy)
                            .justify_start()
                            .child(
                                row()
                                    .w(px(row_text(compact, 24.)))
                                    .gap_3()
                                    .child(
                                        div()
                                            .w(px(48.))
                                            .flex_shrink_0()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_size(px(12.))
                                            .text_color(quiet)
                                            .child(format!("#{}", pr.number)),
                                    )
                                    .child(
                                        column()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .one_line()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(pr.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .one_line()
                                                    .text_size(px(12.))
                                                    .text_color(quiet)
                                                    .child(format!("{} into {}", pr.head, pr.base)),
                                            ),
                                    ),
                            )
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.pr_selection = Some(selection.clone());
                                app.details = Details::default();
                                app.inspect_pr_checks(&selection, window, cx);
                                cx.notify();
                            })),
                    ),
            );
        }
        if visible == 0 {
            list = list.child(section("No matching pull requests", cx));
        }
        let mut detail = column().flex_1().min_w_0().min_h_0().overflow_hidden();
        if let Some(pr) = &self.pr_selection {
            let checkout = pr.clone();
            let browser = pr.number.clone();
            let inspect = pr.clone();
            let mut checks = scroller("pr-checks-list");
            let (mut passed, mut failed, mut waiting) = (0, 0, 0);
            if self.details.title == "Checks" {
                if self.details.text.trim().is_empty() {
                    checks = checks.child(section("No checks reported for this pull request.", cx));
                }
                for (ix, line) in self.details.text.lines().enumerate() {
                    let fields: Vec<_> = line.split('\t').collect();
                    if fields.len() < 4 {
                        continue;
                    }
                    let state = fields[1];
                    let tone = match fields[2] {
                        "pass" => {
                            passed += 1;
                            cx.theme().success
                        }
                        "fail" | "cancel" => {
                            failed += 1;
                            cx.theme().danger
                        }
                        _ => {
                            waiting += 1;
                            cx.theme().muted_foreground
                        }
                    };
                    let mut item = row()
                        .min_h(px(ROW))
                        .flex_shrink_0()
                        .px_5()
                        .gap_3()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(
                            div()
                                .w(px(96.))
                                .flex_shrink_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(tone)
                                .child(
                                    match state {
                                        "SUCCESS" => "Passed",
                                        "FAILURE" | "ERROR" => "Failed",
                                        "TIMED_OUT" => "Timed out",
                                        "STARTUP_FAILURE" => "Did not start",
                                        "ACTION_REQUIRED" => "Needs action",
                                        "CANCELLED" => "Cancelled",
                                        "SKIPPED" => "Skipped",
                                        "NEUTRAL" => "Neutral",
                                        "IN_PROGRESS" => "In progress",
                                        "QUEUED" | "PENDING" => "Queued",
                                        other => other,
                                    }
                                    .to_owned(),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .one_line()
                                .child(fields[0].to_owned()),
                        );
                    if fields[2] == "fail"
                        && let Some(run) = fields[3]
                            .split_once("/actions/runs/")
                            .and_then(|(_, tail)| tail.split('/').next())
                            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
                    {
                        let run = run.to_owned();
                        item = item.child(
                            self.action(
                                format!("rerun-{ix}"),
                                "Re-run failed jobs",
                                false,
                                false,
                                cx,
                                move |app, w, cx| {
                                    let (Some(session), Some(slug)) =
                                        (app.session(), app.github_slug())
                                    else {
                                        app.report(github::SIGNED_OUT, true, cx);
                                        return;
                                    };
                                    let run = run.clone();
                                    app.external(
                                        "Requesting workflow re-run…",
                                        w,
                                        cx,
                                        move |_| {
                                            github::rerun_failed(&session, &slug, &run).map(|()| {
                                                "Re-run requested. Refresh checks to see progress."
                                                    .into()
                                            })
                                        },
                                    );
                                },
                            )
                            .small()
                            .h(px(26.)),
                        );
                    }
                    checks = checks.child(item);
                }
            }
            let mut tallies = Vec::new();
            for (count, word) in [(passed, "passed"), (failed, "failed"), (waiting, "other")] {
                if count > 0 {
                    tallies.push(format!("{count} {word}"));
                }
            }
            detail = detail
                .child(
                    column()
                        .flex_shrink_0()
                        .px_5()
                        .pt_3()
                        .pb_3()
                        .gap_2()
                        .child(title(format!("#{}  {}", pr.number, pr.title), compact))
                        .child(caption(
                            format!("Open · Merge {} into {}", pr.head, pr.base),
                            cx,
                        ))
                        .child(
                            row()
                                .flex_wrap()
                                .gap_2()
                                .pt_1()
                                .child(self.action(
                                    "pr-checkout",
                                    "Checkout branch",
                                    true,
                                    false,
                                    cx,
                                    move |app, w, cx| {
                                        let pr = checkout.clone();
                                        app.mutate(
                                            "Checking out pull request…",
                                            w,
                                            cx,
                                            move |root| {
                                                git::checkout_pull_request(
                                                    root,
                                                    &pr.number,
                                                    &pr.head,
                                                    pr.same_repository,
                                                )
                                            },
                                        );
                                    },
                                ))
                                .child(self.action(
                                    "pr-browser",
                                    "Open on GitHub",
                                    false,
                                    false,
                                    cx,
                                    move |app, _, cx| {
                                        app.view_on_github(&format!("/pull/{browser}"), cx)
                                    },
                                )),
                        ),
                )
                .child(
                    row()
                        .flex_shrink_0()
                        .h(px(38.))
                        .px_5()
                        .gap_3()
                        .bg(cx.theme().muted)
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(readable("pr-checks-heading", "Checks")),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .one_line()
                                .text_size(px(13.))
                                .text_color(cx.theme().muted_foreground)
                                .child(readable("pr-checks-summary", tallies.join(" · "))),
                        )
                        .child(
                            self.action(
                                "pr-checks",
                                "Refresh checks",
                                false,
                                false,
                                cx,
                                move |app, w, cx| app.inspect_pr_checks(&inspect, w, cx),
                            )
                            .small()
                            .h(px(26.)),
                        ),
                )
                .child(checks);
        } else {
            detail = detail.child(empty(
                "No pull request selected",
                "Select a pull request to check out its branch or review checks.",
                cx,
            ));
        }
        let sidebar = sidebar(compact, cx)
            .child(
                self.list_head(
                    plural(
                        requests.len(),
                        "open pull request",
                        "open pull requests",
                    ),
                    if self.pull_task.is_some() {
                        "Refreshing…".to_owned()
                    } else {
                        String::new()
                    },
                    "Filter pull requests",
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
                    .child(create)
                    .child(issue)
                    .child(reload.ghost()),
            );
        div().flex().flex_1().min_h_0().child(sidebar).child(detail)
    }

    pub(crate) fn inspect_pr_checks(
        &mut self,
        pr: &github::PullRequest,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(session), Some(slug)) = (self.session(), self.github_slug()) else {
            return;
        };
        let sha = pr.sha.clone();
        self.inspect("Checks".into(), window, cx, move |_| {
            github::checks(&session, &slug, &sha)
        });
    }
}
