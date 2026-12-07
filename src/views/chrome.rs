use super::*;


impl GitDesk {
    /// A button that opens a list of actions under it. The list is ordinary buttons, so the
    /// keyboard and screen readers reach every action: Enter opens it on the first one, the
    /// arrow keys move through it, and Escape or leaving it closes it.
    pub(crate) fn menu(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
        entries: impl FnOnce() -> Vec<MenuEntry>,
    ) -> Popover {
        let label: SharedString = label.into();
        let open = self.menu == Some(id) && !self.busy;
        let trigger = Button::new(id)
            .named(label.clone())
            .h(px(34.))
            .disabled(self.busy)
            .child(row().gap_2().child(label).child(icons::glyph(
                icons::Glyph::Chevron,
                cx.theme().muted_foreground,
            )))
            .on_click(cx.listener(move |app, event: &ClickEvent, window, cx| {
                // The click has just focused this button.
                app.menu_return = window.focused(cx);
                // A pointer press has already opened or closed the menu by the time it clicks.
                // Focus on the button would read as leaving the open menu and close it, so it
                // goes back to the list before a frame can report the move.
                if !event.is_keyboard() {
                    if app.menu == Some(id) {
                        app.menu_focus.focus(window, cx);
                    }
                    return;
                }
                if app.menu == Some(id) {
                    app.close_menu(window, cx);
                } else {
                    app.close_menu(window, cx);
                    app.menu = Some(id);
                    app.menu_focus.focus(window, cx);
                    cx.notify();
                }
            }));
        let scope = self.menu_focus.clone();
        let entries = if open { entries() } else { Vec::new() };
        // Where each entry that takes focus sits in the list, so that a long list scrolls to
        // the one the arrow keys reach.
        let stops: Vec<usize> = entries.iter().enumerate().filter(|(_, entry)| entry.is_some()).map(|(ix, _)| ix).collect();
        let scroll = self.menu_scroll.clone();
        let mut list = column()
            .id("menu-list")
            .track_focus(&self.menu_focus)
            .track_scroll(&self.menu_scroll)
            .max_h(px(360.))
            .overflow_y_scroll()
            .on_key_down(cx.listener(move |app, event: &KeyDownEvent, window, cx| {
                let back = match event.keystroke.key.as_str() {
                    "down" => false,
                    "up" => true,
                    _ => return,
                };
                step_focus(&scope, back, window, cx);
                // Focus wraps round the list, and so does this.
                let count = stops.len();
                if count > 0 {
                    let at = match (app.menu_at, back) {
                        (None, false) => 0,
                        (None, true) => count - 1,
                        (Some(at), false) => (at + 1) % count,
                        (Some(at), true) => (at + count - 1) % count,
                    };
                    app.menu_at = Some(at);
                    scroll.scroll_to_item(stops[at]);
                    // The scroll is applied when the list is next drawn.
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .min_w(px(220.))
            .p_1()
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().input)
            .rounded(cx.theme().radius);
        for (ix, entry) in entries.into_iter().enumerate() {
            let Some((label, run)) = entry else {
                list = list.child(div().h(gpui::px(1.)).my_1().bg(cx.theme().border));
                continue;
            };
            list = list.child(
                self.action(format!("{id}-{ix}"), label, false, false, cx, move |app, w, cx| {
                    app.close_menu(w, cx);
                    run(app, w, cx);
                })
                .ghost()
                .justify_start()
                .w_full(),
            );
        }
        // The drop fades up out of the trigger's edge as the library's own dropdowns do:
        // 150ms on an ease-out curve, the shadow rising with the cube of the fade so it
        // stays under the panel while both are translucent.
        let ring = cx.theme().foreground.alpha(SURFACE_RING);
        let list = list.relative().with_animation(
            ElementId::Name(format!("menu-drop-{id}").into()),
            Animation::new(ENTER).with_easing(ease_out_cubic),
            move |list, delta| {
                list.top(px(-8. * (1. - delta)))
                    .opacity(delta)
                    .shadow(surface_shadow(ring, delta * delta * delta))
            },
        );
        let view = cx.weak_entity();
        Popover::new(id)
            .appearance(false)
            // Opening hands focus to the list. Left to the popover, focus goes to a handle of
            // its own, which reads as focus leaving the menu and closes it again.
            .track_focus(&self.menu_focus)
            .open(open)
            .on_open_change(move |open, window, cx| {
                let _ = view.update(cx, |app, cx| {
                    if !*open {
                        app.close_menu(window, cx);
                    } else if !app.busy {
                        app.close_menu(window, cx);
                        app.menu = Some(id);
                        cx.notify();
                    }
                });
            })
            .trigger(trigger)
            .child(list)
    }

    pub(crate) fn action(
        &self,
        button_id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        primary: bool,
        disabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        let disabled = disabled || self.busy;
        let label = label.into();
        let button = Button::new(button_id)
            .named(label.clone())
            .with_size(scaled(34., cx))
            .h(px(34.))
            .px_3()
            .disabled(disabled);
        let button = if primary {
            let color = if disabled {
                cx.theme().muted_foreground
            } else {
                cx.theme().primary_foreground
            };
            button.primary().child(
                div()
                    .text_color(color)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label),
            )
        } else {
            button.label(label)
        };
        button.on_click(cx.listener(move |app, _, window, cx| action(app, window, cx)))
    }

    /// The button inside a list row. Its text is given `width`, so a long name ends in an
    /// ellipsis instead of running under the next column.
    pub(crate) fn row_action(
        &self,
        button_id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        width: f32,
        selected: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Button {
        let label = label.into();
        Button::new(button_id)
            .named(label.clone())
            .tooltip(label.clone())
            .option(selected)
            .map(|b| clear_style(b, selected, cx))
            .disabled(self.busy)
            .justify_start()
            .w_full()
            .h(px(ROW - 1.))
            .px_3()
            .rounded(px(0.))
            .child(div().w(px(width)).one_line().child(label))
            .on_click(cx.listener(move |app, _, window, cx| action(app, window, cx)))
    }

    pub(crate) fn git_button(
        &self,
        key: impl Into<SharedString>,
        label: &str,
        args: Vec<String>,
        confirm: Option<&'static str>,
        cx: &mut Context<Self>,
    ) -> Button {
        self.action(
            key,
            label.to_owned(),
            false,
            false,
            cx,
            move |app, window, cx| {
                if let Some(prompt) = confirm {
                    app.confirm(prompt, args.clone(), window, cx);
                } else {
                    app.command(args.clone(), "Running Git…", window, cx);
                }
            },
        )
    }

    /// Marks Settings while a newer release is waiting there.
    pub(crate) fn page_label(&self, page: Page) -> &'static str {
        if page == Page::Settings && matches!(self.update, update::Status::Available(_)) {
            "Settings • Update"
        } else {
            page.label()
        }
    }

    /// The top of a page's list column: what it lists, a note on its state, and the filter.
    pub(crate) fn list_head(
        &self,
        title: String,
        note: String,
        filter: impl Into<SharedString>,
        cx: &App,
    ) -> Div {
        column()
            .flex_shrink_0()
            .p_3()
            .gap_2()
            .child(
                row()
                    .items_end()
                    .justify_between()
                    .child(heading(title))
                    .when(!note.is_empty(), |head| head.child(caption(note, cx))),
            )
            .child(
                Input::new(&self.filter, filter)
                    .h(px(34.))
                    .prefix(icons::search(cx.theme().muted_foreground)),
            )
    }

    /// The icon rail beside the work: every page as a drawn icon, ink in both themes. The
    /// open page is a teal square.
    pub(crate) fn rail(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut rail = column()
            .w(px(56.))
            .flex_shrink_0()
            .items_center()
            .pt_2()
            .gap_1()
            .bg(rgb(RAIL))
            .child(
                div()
                    .size(px(38.))
                    .mb_2()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.))
                    .bg(cx.theme().primary)
                    .child(icons::glyph(icons::Glyph::Check, cx.theme().primary_foreground)),
            );
        for (page, symbol) in [
            (Page::Repositories, "icons/folder.svg"),
            (Page::Changes, "icons/file-text.svg"),
            (Page::History, "icons/clock.svg"),
            (Page::Xray, "icons/scan.svg"),
            (Page::Branches, "icons/git-branch.svg"),
            (Page::PullRequests, "icons/git-pull-request.svg"),
        ] {
            rail = rail.child(self.rail_button(page, symbol, window, cx));
        }
        rail.child(div().flex_1())
            .child(self.rail_button(Page::Settings, "icons/settings.svg", window, cx))
    }

    /// One page as a rail button. The name carries to screen readers and the tooltip.
    pub(crate) fn rail_button(
        &self,
        page: Page,
        symbol: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Button {
        let active = self.page == page;
        let quiet = rgb(RAIL_QUIET).into();
        let ink = cx.theme().primary_foreground;
        // The open page stays teal under the pointer: its ink would vanish on the rail's hover.
        let hover = if active {
            cx.theme().primary_hover
        } else {
            rgb(RAIL_HOVER).into()
        };
        // The teal square fades in and out over 120ms as pages change, on the library's
        // own value transition rather than hand-rolled timing; it adopts the target at
        // once when the system asks for reduced motion.
        let fill = gpui_base::motion::transition(
            SharedString::from(format!("rail-fill-{}", page.label())),
            if active { cx.theme().primary } else { cx.theme().transparent },
            gpui_base::motion::Transition::new(Duration::from_millis(120)).ease(ease_out_cubic),
            window,
            cx,
        );
        Button::new(format!("rail-{}", page.label()))
            .named(self.page_label(page))
            // Screen readers hear which page is open, as they did with the tab strip.
            .selection(active)
            .tooltip(self.page_label(page))
            .map(|b| painted(b, fill, if active { ink } else { quiet }, hover, cx))
            .disabled(self.busy)
            .h(px(38.))
            .w(px(38.))
            .p_0()
            .rounded(px(10.))
            .child(
                icons::rail_icon(symbol, if active { ink } else { quiet }, 18.),
            )
            .on_click(cx.listener(move |app, _, w, cx| app.navigate(page, w, cx)))
    }

    /// The top bar over the work: where the work comes from, the branch that carries it, and
    /// where it goes, then the sync tools at the right. Sits on the paper under a 2px rule.
    pub(crate) fn toolbar(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let mut bar = div()
            .flex()
            .items_center()
            .gap_1()
            .h(px(52.))
            .flex_shrink_0()
            .px_2()
            .gap_2()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .border_b_1()
            .border_color(rule(cx))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .px_4()
                    .font_family(DISPLAY)
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("GitDesk"),
            );
        if self.wants_sign_in() {
            // The sign-in screen stands alone: the bar carries only the name.
            return bar;
        }
        let Some(repo) = &self.repo else {
            let next = if self.page == Page::Repositories {
                Page::Settings
            } else {
                Page::Repositories
            };
            return bar.child(div().flex_1()).child(
                Button::new(next.label())
                    .named(self.page_label(next))
                    .h(px(36.))
                    .px_4()
                    .rounded(cx.theme().radius)
                    .disabled(self.busy)
                    .label(self.page_label(next))
                    .on_click(cx.listener(move |app, _, w, cx| app.navigate(next, w, cx))),
            );
        };
        let name = repo
            .root
            .file_name()
            .unwrap_or(repo.root.as_os_str())
            .to_string_lossy()
            .into_owned();
        for (page, value) in [
            (Page::Repositories, name),
            (Page::Branches, repo.branch.clone()),
        ] {
            bar = bar.child(
                Button::new(format!("bar-{}", page.label()))
                    .named(format!("{}: {value}", page.label()))
                    .selection(self.page == page)
                    .when(self.page == page, |b| b.bg(cx.theme().muted))
                    .disabled(self.busy)
                    .h(px(36.))
                    .min_w(px(if compact { 96. } else { 120. }))
                    .max_w(px(280.))
                    .px_4()
                    .rounded(cx.theme().radius)
                    .justify_start()
                    .child(
                        div()
                            .min_w_0()
                            .one_line()
                            .font_family(DISPLAY)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(value),
                    )
                    .on_click(cx.listener(move |app, _, w, cx| app.navigate(page, w, cx))),
            );
        }
        let has_remote =
            repo.origin.is_some() || !repo.upstream.is_empty() || !repo.remote.is_empty();
        bar = bar.child(div().flex_1());
        if !compact {
            let remote = if !repo.upstream.is_empty() {
                repo.upstream.clone()
            } else if has_remote {
                "Not published".to_owned()
            } else {
                "No remote".to_owned()
            };
            bar = bar.child(
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .max_w(px(300.))
                    .px_2()
                    .text_size(px(13.))
                    .text_color(cx.theme().muted_foreground)
                    .one_line()
                    .child(remote),
            );
        }
        let mut tools = row().gap_2().pr_2().flex_shrink_0();
        if has_remote {
            let (icon, label) = if repo.behind > 0 {
                (
                    icons::Glyph::Pull,
                    format!("Pull {}", plural(repo.behind as usize, "commit", "commits")),
                )
            } else if repo.ahead > 0 || !repo.unpushed_tags.is_empty() {
                (
                    icons::Glyph::Push,
                    if repo.ahead > 0 {
                        format!("Push {}", plural(repo.ahead as usize, "commit", "commits"))
                    } else {
                        format!("Push {}", plural(repo.unpushed_tags.len(), "tag", "tags"))
                    },
                )
            } else {
                (icons::Glyph::Fetch, "Fetch remote".to_owned())
            };
            // Commits waiting to move make this the teal button; an idle fetch stays quiet.
            let waiting = !matches!(icon, icons::Glyph::Fetch);
            tools = tools.child(
                Button::new("sync")
                    .named(label.clone())
                    // The border keeps the pill the size of its quiet, bordered state.
                    .when(waiting, |b| b.primary().border_1())
                    .disabled(self.busy)
                    .h(px(36.))
                    .rounded(cx.theme().radius)
                    .px_4()
                    .child(icons::glyph(
                        icon,
                        if waiting {
                            cx.theme().primary_foreground
                        } else {
                            cx.theme().foreground
                        },
                    ))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                    .on_click(cx.listener(move |app, _, w, cx| match icon {
                        icons::Glyph::Pull => app.pull(w, cx),
                        icons::Glyph::Push => app.push(w, cx),
                        _ => app.fetch(w, cx),
                    })),
            );
        }
        let label = if compact { "Actions" } else { "Repository actions" };
        tools = tools.child(
            self.menu("repo-actions", label, cx, || {
                let mut entries = Vec::new();
                for (id, label) in [
                    ("fetch", "Fetch remote"),
                    ("pull", "Pull commits"),
                    ("push", "Push commits"),
                    ("force-push", "Force push…"),
                    ("refresh", "Refresh local changes"),
                    ("undo-discard", "Restore last discarded changes…"),
                    ("github", "View on GitHub"),
                ] {
                    // Offered only when the branch has gone both ways; the sync pill already
                    // carries the everyday push.
                    if id == "force-push"
                        && !self.repo.as_ref().is_some_and(|r| {
                            !r.upstream.is_empty() && r.ahead > 0 && r.behind > 0
                        })
                    {
                        continue;
                    }
                    // A repository without a remote has nothing to fetch, pull or view.
                    if matches!(id, "fetch" | "pull" | "push" | "github")
                        && !self
                            .repo
                            .as_ref()
                            .is_some_and(|r| r.origin.is_some() || !r.upstream.is_empty() || !r.remote.is_empty())
                    {
                        continue;
                    }
                    entries.push(entry(label, move |app, w, cx| match id {
                        "fetch" => app.fetch(w, cx),
                        "pull" => app.pull(w, cx),
                        "push" => app.push(w, cx),
                        "force-push" => app.force_push(w, cx),
                        "refresh" => app.refresh(w, cx),
                        "undo-discard" => app.restore_discard(w, cx),
                        _ => app.view_on_github("", cx),
                    }));
                }
                entries.push(None);
                for (_ix, editor) in self.editors.iter().enumerate() {
                    let path = editor.path.clone();
                    entries.push(entry(format!("Open in {}", editor.name), move |app, w, cx| {
                        if let Some(root) = app.root() {
                            app.launch_editor(Some(path.clone()), root, w, cx);
                        }
                    }));
                }
                entries.extend([
                    entry("Open in terminal", |app, w, cx| app.open_terminal(w, cx)),
                    entry(REVEAL, |app, w, cx| app.reveal(None, w, cx)),
                    None,
                    entry("Open another folder", |app, w, cx| app.choose_folder(w, cx)),
                ]);
                if self.repo.as_ref().is_some_and(|r| r.origin.is_none()) {
                    entries.push(entry("Publish repository…", |app, w, cx| app.publish(w, cx)));
                }
                entries
            }),
        );
        bar.child(tools)
    }

    pub(crate) fn form_view(&self, cx: &mut Context<Self>) -> Option<Div> {
        let form = self.form.as_ref()?;
        let field_label = |label: &'static str| {
            div()
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label)
        };
        if matches!(form, Form::Clone) && self.page == Page::Repositories {
            let mut contents = column()
                .p_5()
                .gap_4()
                .child(
                    row()
                        .justify_between()
                        .child(heading("Clone repository"))
                        .child(
                            self.action("close-clone", "Close", false, false, cx, |app, w, cx| {
                                app.dismiss_form(w, cx)
                            })
                            .small()
                            .h(px(28.))
                            .ghost(),
                        ),
                )
                .child(
                    segmented(cx).children(
                        [
                            (CloneSource::GitHub, "GitHub"),
                            (CloneSource::Enterprise, "Enterprise"),
                            (CloneSource::Url, "URL"),
                        ]
                        .into_iter()
                        .map(|(source, label)| {
                            let on = self.clone_source == source;
                            self.action(
                                format!("clone-{label}"),
                                label,
                                false,
                                false,
                                cx,
                                move |app, w, cx| app.change_clone_source(source, w, cx),
                            )
                            .map(|b| list_style(b, on, cx))
                            .selection(on)
                            .rounded(px(0.))
                            .h(px(32.))
                            .flex_1()
                        }),
                    ),
                )
                .when(self.clone_source == CloneSource::Enterprise, |pane| {
                    pane.child(
                        row()
                            .gap_2()
                            .child(div().flex_1().min_w_0().child(
                                Input::new(&self.clone_host, "Enterprise host")
                                    .h(px(34.))
                                    .disabled(self.busy),
                            ))
                            .child(self.action(
                                "load-host",
                                "Load repositories",
                                false,
                                false,
                                cx,
                                |app, w, cx| app.load_clone_repos(w, cx),
                            )),
                    )
                })
                .when(self.clone_source == CloneSource::Url, |pane| {
                    pane.child(
                        column()
                            .gap_1()
                            .child(field_label("Repository URL"))
                            .child(
                                Input::new(&self.field, form.fields().0)
                                    .h(px(34.))
                                    .disabled(self.busy),
                            ),
                    )
                })
                .when(self.clone_source != CloneSource::Url, |pane| {
                    let query = self.clone_search.read(cx).value().to_lowercase();
                    let selected = self.field.read(cx).value();
                    let mut list = column()
                        .id("clone-picker")
                        .flex_shrink_0()
                        .overflow_y_scrollbar()
                        .h_auto();
                    let mut count = 0;
                    for (ix, (name, url)) in self
                        .clone_repos
                        .iter()
                        .enumerate()
                        .filter(|(_, (name, _))| name.to_lowercase().contains(&query))
                    {
                        count += 1;
                        let target = url.clone();
                        let on = selected.as_ref() == url;
                        list = list.child(
                            // The dialog is 520 wide: its border, padding and the button's own
                            // padding leave this much for a repository name.
                            list_row(on, cx).pr_0().child(self.row_action(
                                format!("clone-choice-{ix}"),
                                name.clone(),
                                520. - 4. - 40. - 24. - 12.,
                                on,
                                cx,
                                move |app, w, cx| {
                                    app.field.update(cx, |input, cx| {
                                        input.set_value(target.clone(), w, cx)
                                    });
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    pane.child(
                        Input::new(&self.clone_search, "Find a repository")
                            .h(px(34.))
                            .prefix(icons::search(cx.theme().muted_foreground)),
                    )
                    .child(
                        div()
                            .border_t_1()
                            .border_color(rule(cx))
                            .child(list.h(px((count as f32 * (ROW + 1.)).min(4. * (ROW + 1.))))),
                    )
                    .when(self.error, |pane| {
                        pane.child(
                            div()
                                .text_color(cx.theme().danger)
                                .child(readable("clone-error", self.status.clone())),
                        )
                    })
                })
                .child(
                    column()
                        .gap_1()
                        .child(field_label("Local path"))
                        .child(
                            Input::new(&self.field2, form.fields().1.unwrap_or("Local path"))
                                .h(px(34.))
                                .disabled(self.busy),
                        ),
                );
            contents = contents.child(
                row()
                    .justify_end()
                    .gap_2()
                    .child(
                        self.action("cancel-clone", "Cancel", false, false, cx, |app, w, cx| {
                            app.dismiss_form(w, cx)
                        }),
                    )
                    .child(self.action(
                        "submit-clone",
                        "Clone",
                        true,
                        self.clone_source != CloneSource::Url
                            && self.field.read(cx).value().is_empty(),
                        cx,
                        |app, w, cx| app.apply_form(w, cx),
                    )),
            );
            return Some(contents);
        }

        // What a new repository starts with, under its name and folder.
        let starter = matches!(form, Form::NewRepository).then(|| {
            let toggle = |id: &'static str, label: &'static str, on: bool, flip: fn(&mut git::Starter)| {
                Button::new(id)
                    .named(label)
                    .checked(on)
                    .h(px(34.))
                    .disabled(self.busy)
                    .child(row().gap_2().child(checkbox(on, false, cx)).child(label))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        flip(&mut app.starter);
                        cx.notify();
                    }))
            };
            let readme = toggle("starter-readme", "Add a README", self.starter.readme, |starter| {
                starter.readme = !starter.readme
            });
            let commit = toggle("starter-commit", "Make the first commit", self.starter.commit, |starter| {
                starter.commit = !starter.commit
            });
            // GitHub's lists, or why they are not there yet.
            let (ignores, licenses, missing) = match &self.templates {
                Some(Ok((ignores, licenses))) => (&ignores[..], &licenses[..], None),
                Some(Err(_)) => (&[][..], &[][..], Some("unavailable")),
                None => (&[][..], &[][..], Some("loading…")),
            };
            let shown = |chosen: Option<&String>| {
                chosen.map_or_else(|| missing.unwrap_or("none").to_owned(), Clone::clone)
            };
            let ignore_label = format!(".gitignore: {}", shown(self.starter.ignore.as_ref()));
            let license_label = format!("License: {}", shown(self.starter.license.as_ref().map(|(_, name)| name)));
            row()
                .flex_wrap()
                .gap_2()
                .child(readme)
                .child(self.menu("starter-ignore", ignore_label, cx, || {
                    let none = entry("None", |app, _, cx| {
                        app.starter.ignore = None;
                        cx.notify();
                    });
                    let names = ignores.iter().map(|name| {
                        let chosen = name.clone();
                        entry(name.clone(), move |app, _, cx| {
                            app.starter.ignore = Some(chosen.clone());
                            cx.notify();
                        })
                    });
                    [none].into_iter().chain(names).collect()
                }))
                .child(self.menu("starter-license", license_label, cx, || {
                    let none = entry("None", |app, _, cx| {
                        app.starter.license = None;
                        cx.notify();
                    });
                    let names = licenses.iter().map(|license| {
                        let chosen = license.clone();
                        entry(license.1.clone(), move |app, _, cx| {
                            app.starter.license = Some(chosen.clone());
                            cx.notify();
                        })
                    });
                    [none].into_iter().chain(names).collect()
                }))
                .child(commit)
        });
        let (label, second) = form.fields();
        let mut form_row = row().items_end().gap_2().child(
            column()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(caption(label, cx))
                .child(
                    Input::new(&self.field, form.fields().0)
                        .h(px(34.))
                        .disabled(self.busy),
                ),
        );
        if let Some(label) = second {
            form_row = form_row.child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(caption(label, cx))
                    .child(
                        Input::new(&self.field2, form.fields().1.unwrap_or("Local path"))
                            .h(px(34.))
                            .disabled(self.busy),
                    ),
            );
        }
        Some(
            column()
                .flex_shrink_0()
                .px_5()
                .py_3()
                .gap_2()
                .bg(cx.theme().muted)
                .border_b_1()
                .border_color(rule(cx))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(form.title()))
                .child(
                    form_row
                        .child(self.action(
                            "form-cancel",
                            "Cancel",
                            false,
                            false,
                            cx,
                            |app, w, cx| app.dismiss_form(w, cx),
                        ))
                        .child(self.action(
                            "form-submit",
                            form.title(),
                            true,
                            false,
                            cx,
                            |app, w, cx| app.apply_form(w, cx),
                        )),
                )
                .children(starter),
        )
    }

    /// The first screen while no GitHub account is signed in.
    pub(crate) fn welcome(&self, cx: &mut Context<Self>) -> Div {
        // Until the saved sign-in has been looked up there is nothing to decide yet.
        let checking = matches!(self.account, Account::Checking);
        column().size_full().child(
            column()
                .w_full()
                .max_w(px(640.))
                .p_6()
                .gap_3()
                .child(title("Sign in to GitHub", false))
                .child(div().child(readable(
                    "sign-in-purpose",
                    "GitDesk uses your GitHub account to list pull requests, checks and your repositories, and to publish a repository.",
                )))
                .child(caption(
                    "Git keeps the sign-in in its credential manager, the one fetch, pull and push already use. GitDesk stores no password or token of its own.",
                    cx,
                ))
                .child(
                    row()
                        .flex_wrap()
                        .gap_2()
                        .pt_2()
                        .child(self.action(
                            "sign-in",
                            "Sign in with your browser",
                            true,
                            checking,
                            cx,
                            |app, w, cx| app.sign_in(w, cx),
                        ))
                        .child(self.action(
                            "sign-in-token",
                            "Use a token…",
                            false,
                            checking,
                            cx,
                            |app, w, cx| app.open_form(Form::Token, w, cx),
                        ))
                        .child(
                            self.action(
                                "sign-in-skip",
                                "Skip for now",
                                false,
                                false,
                                cx,
                                |app, _, cx| app.skip_sign_in(cx),
                            )
                            .ghost(),
                        ),
                )
                .child(caption(
                    "Local repositories and other Git hosts work without signing in. You can sign in later from Settings, under Accounts.",
                    cx,
                )),
        )
    }

    pub(crate) fn repositories(&self, cx: &mut Context<Self>) -> Div {
        let first_run = self.recent.is_empty();
        let actions = row()
            .flex_wrap()
            .gap_2()
            .child(self.action(
                "add-local",
                "Open a folder…",
                first_run,
                false,
                cx,
                |app, w, cx| app.choose_folder(w, cx),
            ))
            .child(self.action(
                "clone-repo",
                "Clone repository…",
                false,
                false,
                cx,
                |app, w, cx| app.open_form(Form::Clone, w, cx),
            ))
            .child(
                self.action(
                    "create-repo",
                    "Create new…",
                    false,
                    false,
                    cx,
                    |app, w, cx| app.open_form(Form::NewRepository, w, cx),
                )
                .ghost(),
            );
        if first_run {
            return column().size_full().child(
                column()
                    .w_full()
                    .max_w(px(690.))
                    .p_6()
                    .gap_3()
                    .child(title("Open a repository", false))
                    .child(caption(
                        "Open a project from your computer, or clone one from GitHub to start reviewing changes.",
                        cx,
                    ))
                    .child(actions),
            );
        }
        let search = self.filter.read(cx).value().to_lowercase();
        let mut list = scroller("recent-repositories");
        let mut matches = 0;
        for (ix, path) in self.recent.iter().enumerate() {
            let name = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            let location = path.display().to_string();
            if !name.to_lowercase().contains(&search) && !location.to_lowercase().contains(&search)
            {
                continue;
            }
            matches += 1;
            // The repository opened last leads the list, so resuming it is the next step.
            let resume = ix == 0 && search.is_empty();
            let folder = path.clone();
            let current = self.repo.as_ref().is_some_and(|repo| repo.root == *path);
            let label = if current {
                "Review changes"
            } else if resume {
                "Resume work"
            } else {
                "Open"
            };
            let open = self
                .action(
                    format!("recent-{ix}"),
                    label,
                    resume,
                    false,
                    cx,
                    move |app, w, cx| {
                        if app.root().as_ref() == Some(&folder) {
                            app.navigate(Page::Changes, w, cx);
                        } else {
                            app.open(folder.clone(), w, cx);
                        }
                    },
                )
                .tooltip(location.clone())
                .named(if label == "Open" {
                    format!("Open {name}")
                } else {
                    format!("{label} in {name}")
                });
            let listed = path.clone();
            let remove = self
                .action(
                    format!("forget-{ix}"),
                    "Remove",
                    false,
                    false,
                    cx,
                    move |app, _, cx| app.remove_recent(&listed, cx),
                )
                .ghost()
                .tooltip("Remove from this list. The folder stays on disk.")
                .named(format!("Remove {name} from the list"));
            let gone = !path.exists();
            list = list.child(
                row()
                    .min_h(px(52.))
                    .flex_shrink_0()
                    .px_5()
                    .gap_3()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .when(gone, |r| r.opacity(0.55))
                    .child(
                        div()
                            .w(px(28.))
                            .flex_shrink_0()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(12.))
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{:02}", ix + 1)),
                    )
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .child(
                                row()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .one_line()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(name),
                                    )
                                    .when(current, |name| {
                                        name.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(12.))
                                                .text_color(cx.theme().muted_foreground)
                                                .child("Open now"),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .one_line()
                                    .text_size(px(12.))
                                    .text_color(cx.theme().muted_foreground)
                                    .child(if gone {
                                        format!("{location} — the folder is gone")
                                    } else {
                                        location
                                    }),
                            ),
                    )
                    .when(!current, |item| item.child(remove))
                    .child(open),
            );
        }
        if matches == 0 {
            list = list.child(empty(
                "No matching repositories",
                "Try another name or folder path.",
                cx,
            ));
        }
        column()
            .size_full()
            .min_h_0()
            .child(
                row()
                    .flex_shrink_0()
                    .flex_wrap()
                    .items_end()
                    .px_5()
                    .pt_3()
                    .pb_3()
                    .gap_3()
                    .border_b_1()
                    .border_color(rule(cx))
                    .child(title(
                        plural(self.recent.len(), "repository", "repositories"),
                        false,
                    ))
                    .child(div().flex_1())
                    .when(self.recent.len() > 1 || !search.is_empty(), |head| {
                        head.child(
                            div().w(px(230.)).child(
                                Input::new(&self.filter, "Search repositories")
                                    .h(px(34.))
                                    .prefix(icons::search(cx.theme().muted_foreground)),
                            ),
                        )
                    })
                    .child(actions),
            )
            .child(list)
    }

    pub(crate) fn publish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.session() else {
            self.report(github::SIGNED_OUT, true, cx);
            return;
        };
        self.ask(
            "Publish this repository to GitHub?",
            "GitDesk will create a private repository on your account, named after this folder, and push the current branch.",
            "Publish privately",
            window,
            cx,
            move |app, w, cx| {
                app.mutate("Publishing private repository…", w, cx, move |path| {
                    let name = path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .ok_or("This folder has no name to publish under.")?;
                    git::publish(path, &github::create_repository(&session, name)?)
                })
            },
        );
    }

    /// Shows on Branches what a pull request from the current branch would bring into the
    /// default branch, with a button that opens GitHub's form for it.
    pub(crate) fn create_pull_request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = &self.repo else {
            return;
        };
        if self.busy {
            return;
        }
        let (root, branch) = (repo.root.clone(), repo.branch.clone());
        self.navigate(Page::Branches, window, cx);
        self.job(
            "Loading pull request preview…",
            window,
            cx,
            move || git::pull_request_preview(&root),
            move |app, (base, commits, preview), _, cx| {
                app.branch_selection = None;
                app.stash_selection = None;
                app.worktree_selection = None;
                app.details = Details::new(format!("Pull request from {branch}"), preview);
                app.details.pull_request = Some((base, commits));
                app.report("Ready", false, cx);
            },
        );
    }

    /// Opens GitHub's form for a pull request from the current branch into `base`.
    pub(crate) fn open_pull_request_form(&mut self, base: &str, cx: &mut Context<Self>) {
        let branch = self.repo.as_ref().map(|repo| repo.branch.clone()).unwrap_or_default();
        let base = base.strip_prefix("origin/").unwrap_or(base);
        self.view_on_github(
            &format!("/compare/{}...{}?expand=1", github::encoded(base), github::encoded(&branch)),
            cx,
        );
    }

    /// Opens a page of this repository on github.com: `path` is added to its address.
    pub(crate) fn view_on_github(&mut self, path: &str, cx: &mut Context<Self>) {
        match self.github_slug() {
            Some(slug) => {
                cx.open_url(&github::page(&slug, path));
                self.report("Opened GitHub in your browser.", false, cx);
            }
            None => self.report(
                "The origin remote of this repository is not on github.com.",
                true,
                cx,
            ),
        }
    }

    /// Shows a repository file in the file manager, or the repository folder itself.
    pub(crate) fn reveal(
        &mut self,
        file: Option<String>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.external(if cfg!(target_os = "macos") { "Opening Finder…" } else { "Opening file manager…" }, window, cx, move |root| {
            match file.map(|file| root.join(file)) {
                Some(path) if path.exists() => reveal_local(&path),
                Some(path) => open_local(path.parent().unwrap_or(root)),
                None => open_local(root),
            }
        });
    }

    pub(crate) fn open_terminal(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.external("Opening terminal…", window, cx, open_terminal);
    }
}
