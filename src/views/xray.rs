use super::*;

fn size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024. * 1024.))
    } else {
        format!("{} KB", bytes / 1024)
    }
}

impl GitDesk {
    /// X-Ray: what Git hides, put where it can be seen. Secrets in the work, commits on no
    /// branch, the heaviest files, and branches nobody has touched in months.
    pub(crate) fn xray(&self, _repo: &git::Snapshot, compact: bool, cx: &mut Context<Self>) -> Div {
        let query = self.filter.read(cx).value().to_lowercase();
        let mut body = column().id("xray-body").flex_1().min_h_0().overflow_y_scrollbar();
        match &self.xray {
            None => {
                body = body.child(section("Scanning the repository…", cx));
            }
            Some(Err(error)) => {
                body = body.child(section(error.clone(), cx));
            }
            Some(Ok(report)) => {
                let secret_hits: Vec<&git::Secret> = report
                    .secrets
                    .iter()
                    .filter(|secret| {
                        query.is_empty()
                            || [secret.path.as_str(), secret.kind, secret.value.as_str()]
                                .iter()
                                .any(|value| value.to_lowercase().contains(&query))
                    })
                    .collect();
                let lost: Vec<&git::Lost> = report
                    .lost
                    .iter()
                    .filter(|lost| {
                        query.is_empty()
                            || [lost.subject.as_str(), lost.short.as_str(), lost.action.as_str()]
                                .iter()
                                .any(|value| value.to_lowercase().contains(&query))
                    })
                    .collect();
                let big: Vec<&(String, u64)> = report
                    .biggest
                    .iter()
                    .filter(|(path, _)| query.is_empty() || path.to_lowercase().contains(&query))
                    .collect();
                let stale: Vec<&(String, String, bool)> = report
                    .stale
                    .iter()
                    .filter(|(name, _, _)| query.is_empty() || name.to_lowercase().contains(&query))
                    .collect();

                body = body.child(
                    section(
                        format!("Leak guard · {}", plural(secret_hits.len(), "possible secret", "possible secrets")),
                        cx,
                    ),
                );
                if secret_hits.is_empty() {
                    body = body.child(section("No credentials look committed in the changed lines.", cx));
                }
                for secret in secret_hits {
                    body = body.child(
                        row()
                            .gap_3()
                            .min_h(px(ROW))
                            .px_3()
                            .border_b_1()
                            .border_color(rule(cx))
                            .child(
                                div()
                                    .w(px(if compact { 150. } else { 260. }))
                                    .min_w_0()
                                    .one_line()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .child(format!("{}:{}", secret.path, secret.line)),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px_2()
                                    .rounded_full()
                                    .bg(cx.theme().danger.opacity(0.12))
                                    .text_color(cx.theme().danger)
                                    .text_size(px(12.))
                                    .child(secret.kind),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .one_line()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_color(cx.theme().muted_foreground)
                                    .child(secret.value.clone()),
                            ),
                    );
                }

                body = body.child(section("Lost & found · commits on no branch", cx));
                if lost.is_empty() {
                    body = body.child(section("Nothing is lost. Every reflog commit is on a branch.", cx));
                }
                for commit in lost {
                    let entry = (*commit).clone();
                    body = body.child(
                        row()
                            .gap_3()
                            .min_h(px(ROW + 8.))
                            .px_3()
                            .border_b_1()
                            .border_color(rule(cx))
                            .child(
                                column()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().one_line().font_weight(FontWeight::SEMIBOLD).child(commit.subject.clone()))
                                    .child(
                                        div()
                                            .one_line()
                                            .text_size(px(12.))
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!("{} · {} · {} · {}", commit.short, commit.date, commit.author, commit.action)),
                                    ),
                            )
                            .child(self.action(
                                format!("restore-{}", commit.id),
                                "Restore…",
                                false,
                                false,
                                cx,
                                move |app, window, cx| app.restore_lost(&entry, window, cx),
                            )),
                    );
                }

                body = body.child(section("Heavy files · tracked, biggest first", cx));
                if big.is_empty() {
                    body = body.child(section("No tracked file is 256 KB or larger.", cx));
                }
                for (path, bytes) in big {
                    body = body.child(
                        row()
                            .gap_3()
                            .min_h(px(ROW))
                            .px_3()
                            .border_b_1()
                            .border_color(rule(cx))
                            .child(
                                div()
                                    .w(px(70.))
                                    .flex_shrink_0()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .text_color(cx.theme().muted_foreground)
                                    .child(size(*bytes)),
                            )
                            .child(div().flex_1().min_w_0().one_line().child(path.clone())),
                    );
                }

                let prunable: Vec<&String> = report
                    .prunable
                    .iter()
                    .filter(|path| query.is_empty() || path.to_lowercase().contains(&query))
                    .collect();
                body = body.child(section("Worktrees · folder missing", cx));
                if prunable.is_empty() {
                    body = body.child(section("Every worktree still has its folder.", cx));
                }
                for path in prunable {
                    body = body.child(
                        row()
                            .gap_3()
                            .min_h(px(ROW))
                            .px_3()
                            .border_b_1()
                            .border_color(rule(cx))
                            .child(div().flex_1().min_w_0().one_line().child(path.clone()))
                            .child(self.action(format!("prune-{path}"), "Prune", false, false, cx, |app, window, cx| {
                                app.prune_worktrees(window, cx)
                            })),
                    );
                }

                body = body.child(section("Stale branches · no commit in three months", cx));
                if stale.is_empty() {
                    body = body.child(section("No branch has gone quiet.", cx));
                }
                for (name, date, merged) in stale {
                    let branch = name.clone();
                    body = body.child(
                        row()
                            .gap_3()
                            .min_h(px(ROW))
                            .px_3()
                            .border_b_1()
                            .border_color(rule(cx))
                            .child(div().flex_1().min_w_0().one_line().child(name.clone()))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(12.))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(if *merged { format!("{date} · merged") } else { format!("{date} · not merged") }),
                            )
                            .child(self.action(
                                format!("delete-stale-{name}"),
                                "Delete",
                                false,
                                false,
                                cx,
                                move |app, window, cx| app.delete_stale(branch.clone(), window, cx),
                            )),
                    );
                }
            }
        }

        column()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .child(
                row()
                    .p_3()
                    .gap_2()
                    .items_end()
                    .border_b_1()
                    .border_color(rule(cx))
                    .child(div().flex_1().child(heading("X-Ray")))
                    .child(
                        Input::new(&self.filter, "Filter findings")
                            .h(px(34.))
                            .w(px(if compact { 160. } else { 260. })),
                    )
                    .child(self.action("xray-refresh", "Rescan", false, false, cx, |app, window, cx| {
                        app.load_xray(window, cx)
                    })),
            )
            .child(body)
    }
}
