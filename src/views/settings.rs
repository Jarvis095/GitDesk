use super::*;

impl GitDesk {

    pub(crate) fn settings(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let tabs = [
            (SettingsTab::Accounts, "Accounts"),
            (SettingsTab::Git, "Git"),
            (SettingsTab::Integrations, "Integrations"),
            (SettingsTab::Appearance, "Appearance"),
            (SettingsTab::Updates, "Updates"),
        ];
        let rail = column()
            .w(px(if narrow { 150. } else { 200. }))
            .flex_shrink_0()
            .border_r_2()
            .border_color(rule(cx))
            .children(tabs.into_iter().map(|(tab, label)| {
                let selected = self.settings_tab == tab;
                list_row(selected, cx).pr_0().child(
                    Button::new(format!("settings-{label}"))
                        .named(label)
                        .selection(selected)
                        .map(|b| clear_style(b, selected, cx))
                        .disabled(self.busy)
                        .w_full()
                        .h(px(ROW))
                        .px_3()
                        .rounded(px(0.))
                        .justify_start()
                        .label(label)
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.settings_tab = tab;
                            if tab == SettingsTab::Accounts {
                                app.refresh_accounts(cx);
                            }
                            cx.notify();
                        })),
                )
            }));
        let hairline = cx.theme().border;
        // One setting: its name in a fixed column, its controls beside it.
        let setting = |label: &'static str, content: Div| {
            div()
                .flex()
                .when(narrow, |line| line.flex_col().gap_2())
                .when(!narrow, |line| line.items_start().gap_5())
                .py_4()
                .border_b_1()
                .border_color(hairline)
                .child(
                    div()
                        .w(px(180.))
                        .flex_shrink_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(readable(format!("setting-{label}"), label)),
                )
                .child(content.flex_1().min_w_0().gap_2())
        };
        let (name, settings) = match self.settings_tab {
            SettingsTab::Updates => {
                let (status, available) = match &self.update {
                    update::Status::Unchecked => ("Not checked yet.".to_owned(), None),
                    update::Status::Checking => {
                        ("Checking GitHub for a newer release…".to_owned(), None)
                    }
                    update::Status::Current => ("You have the latest release.".to_owned(), None),
                    update::Status::Available(tag) => {
                        (format!("GitDesk {tag} is available."), Some(tag.clone()))
                    }
                    update::Status::Failed(reason) => (reason.clone(), None),
                };
                let failed = matches!(self.update, update::Status::Failed(_));
                let checking = matches!(self.update, update::Status::Checking);
                let mut actions = row().flex_wrap().gap_2();
                if let Some(tag) = available {
                    let notes = format!("{}/tag/{tag}", update::RELEASES);
                    if update::INSTALLS {
                        actions = actions.child(self.action(
                            "install-update",
                            "Download and install",
                            true,
                            false,
                            cx,
                            move |app, w, cx| app.install_update(tag.clone(), w, cx),
                        ));
                    }
                    actions = actions.child(self.action(
                        "release-notes",
                        if update::INSTALLS {
                            "Release notes"
                        } else {
                            "Open download page"
                        },
                        !update::INSTALLS,
                        false,
                        cx,
                        move |_, _, cx| cx.open_url(&notes),
                    ));
                }
                (
                    "Updates",
                    vec![
                        setting(
                            "Installed version",
                            column()
                                .child(
                                    div()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .child(readable(
                                            "update-version",
                                            format!("GitDesk {}", update::CURRENT),
                                        )),
                                )
                                .child(
                                    div()
                                        .when(failed, |line| line.text_color(cx.theme().danger))
                                        .child(readable("update-status", status)),
                                )
                                .child(actions.child(self.action(
                                    "check-updates",
                                    "Check for updates",
                                    false,
                                    checking,
                                    cx,
                                    |app, _, cx| app.check_updates(false, cx),
                                ))),
                        ),
                        setting(
                            "Source",
                            column().child(caption(
                                if cfg!(target_os = "macos") {
                                    "Updates come from GitHub Releases. Each download is checked against the release checksums, and against its Sigstore signature when GitHub CLI is signed in. macOS asks for an administrator's password to install it."
                                } else if cfg!(windows) {
                                    "Updates come from GitHub Releases. Each download is checked against the release checksums, and against its Sigstore signature when GitHub CLI is signed in."
                                } else {
                                    "Updates come from GitHub Releases. Download the package for your system from the release page."
                                },
                                cx,
                            )),
                        ),
                    ],
                )
            }
            SettingsTab::Appearance => {
                let choices = [Appearance::Light, Appearance::Dark, Appearance::System]
                    .into_iter()
                    .map(|theme| {
                        let on = self.appearance == theme;
                        self.action(
                            theme.label(),
                            theme.label(),
                            false,
                            false,
                            cx,
                            move |app, w, cx| app.set_appearance(theme, w, cx),
                        )
                        .map(|b| list_style(b, on, cx))
                        .selection(on)
                        .rounded(px(0.))
                        .h(px(32.))
                    })
                    .collect::<Vec<_>>();
                let chosen = TEXT_SIZE.load(std::sync::atomic::Ordering::Relaxed);
                let sizes = TEXT_SIZES
                    .into_iter()
                    .map(|percent| {
                        let on = chosen == percent;
                        let label = match percent {
                            0 => "System".to_owned(),
                            percent => format!("{percent}%"),
                        };
                        self.action(
                            format!("text-size-{percent}"),
                            label,
                            false,
                            false,
                            cx,
                            move |app, w, cx| app.set_text_size(percent, w, cx),
                        )
                        .map(|b| list_style(b, on, cx))
                        .selection(on)
                        .rounded(px(0.))
                        .h(px(32.))
                    })
                    .collect::<Vec<_>>();
                (
                    "Appearance",
                    vec![
                        setting(
                            "Color theme",
                            column()
                                .child(row().child(segmented(cx).children(choices)))
                                .child(caption(
                                    "System Default follows your operating system appearance.",
                                    cx,
                                )),
                        ),
                        setting(
                            "Text size",
                            column()
                                .child(row().child(segmented(cx).children(sizes)))
                                .child(caption(
                                    if cfg!(windows) {
                                        "System follows Text size in Windows Accessibility settings."
                                    } else {
                                        "System matches your display scaling."
                                    },
                                    cx,
                                )),
                        ),
                    ],
                )
            }
            SettingsTab::Accounts => {
                let mut github = column();
                let mut author = column();
                if let Some(accounts) = &self.accounts {
                    github = match &accounts.profile {
                        Ok((login, name)) => {
                            let url = format!("https://github.com/{login}");
                            let mut identity = column().min_w_0().flex_1();
                            if !name.is_empty() {
                                identity = identity.child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(readable("account-name", name.clone())),
                                );
                            }
                            identity = identity
                                .child(readable("account-login", format!("@{login}")))
                                .child(caption(
                                    match self.session().map(|session| session.source) {
                                        Some(github::Source::Cli) => {
                                            "Signed in through GitHub CLI. Sign out there with gh auth logout."
                                        }
                                        _ => "Signed in through Git's credential manager",
                                    },
                                    cx,
                                ));
                            github.child(
                                row()
                                    .items_start()
                                    .gap_3()
                                    .flex_wrap()
                                    .child(identity)
                                    .child(self.action(
                                        "view-profile",
                                        "View profile",
                                        false,
                                        false,
                                        cx,
                                        move |_, _, cx| cx.open_url(&url),
                                    )),
                            )
                        }
                        Err(reason) => github.child(readable("account-error", reason.clone())),
                    };
                    if !accounts.saved_logins.is_empty() {
                        github = github.child(caption(
                            format!(
                                "Saved in Git Credential Manager: {}",
                                accounts.saved_logins.join(", ")
                            ),
                            cx,
                        ));
                    }
                    author = author.child(caption(
                        if self.repo.is_some() {
                            "Commit identity for this repository"
                        } else {
                            "Default commit identity"
                        },
                        cx,
                    ));
                    for (label, value) in [
                        ("Name", &accounts.author_name),
                        ("Email", &accounts.author_email),
                    ] {
                        author = author.child(
                            row()
                                .gap_3()
                                .child(div().w(px(60.)).flex_shrink_0().child(caption(label, cx)))
                                .child(div().flex_1().min_w_0().child(readable(
                                    format!("author-{label}"),
                                    if value.is_empty() {
                                        "Unconfigured".to_owned()
                                    } else {
                                        value.clone()
                                    },
                                ))),
                        );
                    }
                } else {
                    github = github.child(caption("Checking your account…", cx));
                }
                (
                    "Accounts",
                    vec![
                        setting(
                            "GitHub.com",
                            github.child({
                                let mut actions = row().flex_wrap().gap_2();
                                match self.session().map(|session| session.source) {
                                    None => {
                                        actions = actions
                                            .child(self.action(
                                                "account-sign-in",
                                                "Sign in with your browser",
                                                true,
                                                matches!(self.account, Account::Checking),
                                                cx,
                                                |app, w, cx| app.sign_in(w, cx),
                                            ))
                                            .child(self.action(
                                                "account-token",
                                                "Use a token…",
                                                false,
                                                false,
                                                cx,
                                                |app, w, cx| app.open_form(Form::Token, w, cx),
                                            ));
                                    }
                                    Some(github::Source::Git) => {
                                        let login = self
                                            .accounts
                                            .as_ref()
                                            .and_then(|accounts| accounts.profile.as_ref().ok())
                                            .map(|(login, _)| login.clone())
                                            .unwrap_or_default();
                                        actions = actions.child(self.action(
                                            "account-sign-out",
                                            "Sign out",
                                            false,
                                            false,
                                            cx,
                                            move |app, w, cx| {
                                                let login = login.clone();
                                                app.ask(
                                                    "Sign out of GitHub?",
                                                    "Git forgets the saved sign-in too, so fetch, pull and push will ask for it again.",
                                                    "Sign out",
                                                    w,
                                                    cx,
                                                    move |app, w, cx| app.sign_out(login, w, cx),
                                                );
                                            },
                                        ));
                                    }
                                    Some(github::Source::Cli) => {}
                                }
                                actions.child(self.action(
                                    "auth-refresh",
                                    "Refresh",
                                    false,
                                    self.accounts.is_none(),
                                    cx,
                                    |app, _, cx| app.refresh_accounts(cx),
                                ))
                            }),
                        ),
                        setting(
                            "Git author",
                            author.child(row().child(self.action(
                                "account-author",
                                "Set author identity",
                                false,
                                self.repo.is_none(),
                                cx,
                                |app, w, cx| app.open_form(Form::Identity, w, cx),
                            ))),
                        ),
                        setting(
                            "GitHub Enterprise",
                            column()
                                .child(caption(
                                    "Browse repositories on an Enterprise host signed in through GitHub CLI.",
                                    cx,
                                ))
                                .child(row().child(self.action(
                                    "enterprise-repos",
                                    "Browse repositories",
                                    false,
                                    false,
                                    cx,
                                    |app, w, cx| {
                                        app.navigate(Page::Repositories, w, cx);
                                        app.open_form(Form::Clone, w, cx);
                                        app.change_clone_source(CloneSource::Enterprise, w, cx);
                                    },
                                ))),
                        ),
                    ],
                )
            }
            SettingsTab::Git => (
                "Git",
                vec![setting(
                    "This repository",
                    column()
                        .child(caption(
                            "Set the author and remote for the current repository.",
                            cx,
                        ))
                        .child(
                            row()
                                .flex_wrap()
                                .gap_2()
                                .child(self.action(
                                    "identity",
                                    "Set author identity",
                                    false,
                                    self.repo.is_none(),
                                    cx,
                                    |app, w, cx| app.open_form(Form::Identity, w, cx),
                                ))
                                .child(self.action(
                                    "settings-origin",
                                    "Change origin URL",
                                    false,
                                    self.repo.is_none(),
                                    cx,
                                    |app, w, cx| app.open_form(Form::Remote, w, cx),
                                )),
                        ),
                )],
            ),
            SettingsTab::Integrations => {
                // One button per detected editor that is not already the default.
                let default = self.default_editor().map(|editor| editor.path.clone());
                let mut choices = row().flex_wrap().gap_2().child(self.action(
                    "choose-editor",
                    "Choose application",
                    false,
                    false,
                    cx,
                    |app, w, cx| app.choose_editor(w, cx),
                ));
                for (ix, editor) in self
                    .found
                    .iter()
                    .enumerate()
                    .filter(|(_, editor)| Some(&editor.path) != default.as_ref())
                {
                    let path = editor.path.clone();
                    choices = choices.child(self.action(
                        format!("use-editor-{ix}"),
                        format!("Use {}", editor.name),
                        false,
                        false,
                        cx,
                        move |app, _, cx| app.set_editor(path.clone(), cx),
                    ));
                }
                (
                    "Integrations",
                    vec![
                        setting(
                            "External editor",
                            column()
                                .child(readable(
                                    "editor-name",
                                    self.default_editor()
                                        .map(|editor| editor.name.clone())
                                        .unwrap_or_else(|| {
                                            "No editor was found. Choose the application GitDesk opens for this repository.".into()
                                        }),
                                ))
                                .child(choices)
                                .child(caption(
                                    "GitDesk lists the editors it finds on this computer in the file and repository menus. Open in editor and its shortcut use the one named above.",
                                    cx,
                                ))
                                .child(row().child(self.action(
                                    "open-editor",
                                    "Open repository in editor",
                                    false,
                                    self.repo.is_none() || self.editors.is_empty(),
                                    cx,
                                    |app, w, cx| {
                                        if let Some(root) = app.root() {
                                            app.launch_editor(None, root, w, cx);
                                        }
                                    },
                                ))),
                        ),
                        setting(
                            "Claude",
                            column()
                                .child(readable(
                                    "claude-key",
                                    if self.claude_key {
                                        "An Anthropic API key is saved in Git's credential helper."
                                    } else {
                                        "No API key is saved, so nothing here uses Claude."
                                    },
                                ))
                                .child(
                                    row()
                                        .flex_wrap()
                                        .gap_2()
                                        .child(self.action(
                                            "claude-key-add",
                                            if self.claude_key {
                                                "Replace key…"
                                            } else {
                                                "Add API key…"
                                            },
                                            false,
                                            false,
                                            cx,
                                            |app, w, cx| app.open_form(Form::ClaudeKey, w, cx),
                                        ))
                                        .when(self.claude_key, |keys| {
                                            keys.child(self.action(
                                                "claude-key-remove",
                                                "Remove key",
                                                false,
                                                false,
                                                cx,
                                                |app, w, cx| app.forget_claude_key(w, cx),
                                            ))
                                        }),
                                )
                                .child(caption(
                                    "With a key, Claude can write a commit message from the staged changes and suggest how to resolve a conflicted file. Those changes, or that file, go to Anthropic when you ask and at no other time. Requests are billed to the key's account.",
                                    cx,
                                )),
                        ),
                        setting(
                            "Notifications",
                            column()
                                .child(readable(
                                    "notifications-state",
                                    if self.notifications {
                                        "GitDesk tells you when checks fail on your open pull requests, and when someone reviews them."
                                    } else {
                                        "Notifications are off."
                                    },
                                ))
                                .child(row().child(self.action(
                                    "notifications-toggle",
                                    if self.notifications { "Turn off notifications" } else { "Turn on notifications" },
                                    false,
                                    false,
                                    cx,
                                    |app, _, cx| app.set_notifications(!app.notifications, cx),
                                )))
                                .child(caption(
                                    "GitDesk looks every two minutes at the github.com repository open in it, while you are signed in. With GitDesk in front, the news goes to the status bar instead.",
                                    cx,
                                )),
                        ),
                        setting(
                            "GitHub links",
                            column()
                                .child(readable(
                                    "links-state",
                                    match self.links_caught {
                                        None => "Checking which program opens these links…",
                                        Some(true) => "GitDesk opens the Open with GitHub Desktop links on github.com.",
                                        Some(false) => "GitDesk does not open the Open with GitHub Desktop links on github.com.",
                                    },
                                ))
                                .child(row().child(match self.links_caught {
                                    Some(true) => self.action("links-release", "Stop opening them in GitDesk", false, false, cx, |app, _, cx| {
                                        app.set_links(false, cx)
                                    }),
                                    _ => self.action("links-catch", "Open them in GitDesk", false, self.links_caught.is_none(), cx, |app, _, cx| {
                                        app.set_links(true, cx)
                                    }),
                                }))
                                .child(caption(
                                    "A link to a repository you have opens it, and one to a repository you have not fills in the clone form. GitHub Desktop takes these links back each time it starts, and GitDesk takes them again each time it starts while this is on. Stopping hands them back to the program that had them before.",
                                    cx,
                                )),
                        ),
                        setting(
                            "Git LFS",
                            column().child(row().child(self.action(
                                "lfs-version",
                                "Check installation",
                                false,
                                self.repo.is_none(),
                                cx,
                                |app, w, cx| {
                                    app.external("Checking Git LFS…", w, cx, |root| {
                                        git::git(root, &["lfs", "version"])
                                    })
                                },
                            ))),
                        ),
                        setting(
                            "Repository folder",
                            column().child(row().child(self.action(
                                "folder",
                                "Open folder",
                                false,
                                self.repo.is_none(),
                                cx,
                                |app, w, cx| app.external("Opening folder…", w, cx, open_local),
                            ))),
                        ),
                    ],
                )
            }
        };
        div().flex().size_full().min_h_0().child(rail).child(
            scroller("settings-panel").min_w_0().child(
                column()
                    .w_full()
                    .max_w(px(820.))
                    .px_5()
                    .pt_3()
                    .pb_5()
                    .child(title(name, narrow))
                    .child(
                        column()
                            .mt_3()
                            .border_t_1()
                            .border_color(rule(cx))
                            .children(settings),
                    ),
            ),
        )
    }
}
