use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Menu {
    Catalog,
    Filters,
    Manage,
    Confirm(Change),
}

#[derive(Clone, Copy)]
enum Command {
    Filter(Filter),
    Expand(bool),
    Find,
    Reveal,
    Action(Action),
}

impl Extensions {
    pub(super) fn show_menu(&mut self, menu: Menu) {
        self.clear_action();
        self.menu = Some(menu);
        self.focus = Some(false);
        self.menu_index = match menu {
            Menu::Filters => Filter::ALL
                .iter()
                .position(|f| *f == self.catalog.filter)
                .unwrap_or_default(),
            Menu::Confirm(Change::Uninstall) => 0,
            Menu::Confirm(_) => 1,
            _ => 0,
        };
    }

    fn commands(&self, menu: Menu) -> Vec<(&'static str, Command)> {
        use Command::Action as Run;
        let mut choices = vec![];
        match menu {
            Menu::Catalog => {
                choices.push(("Search extensions", Command::Find));
                choices.push(("Show all extensions", Command::Filter(Filter::All)));
                choices.push(("Expand all groups", Command::Expand(true)));
                choices.push(("Collapse all groups", Command::Expand(false)));
                if self.worker.idle() {
                    choices.push(("Reload local profile", Run(Action::Reload)));
                }
                choices.push((Action::Contribute.resource(), Run(Action::Contribute)));
                choices.push((Action::Suggest.resource(), Run(Action::Suggest)));
            }
            Menu::Filters => choices.extend(Filter::ALL.map(|f| (f.label(), Command::Filter(f)))),
            Menu::Manage => {
                if self.worker.idle() {
                    for &change in &self.catalog.item().changes {
                        choices.push((change.label(), Run(Action::Change(change))));
                    }
                }
                if self.catalog.listing().is_some() {
                    choices.push(("View contents", Run(Action::Contents)));
                    choices.push((Action::Source.resource(), Run(Action::Source)));
                    choices.push(("Copy extension details", Run(Action::CopyListing)));
                }
                choices.push(("Copy extension ID", Run(Action::CopyId)));
                choices.push(("Show in catalog", Command::Reveal));
            }
            Menu::Confirm(_) => {}
        }
        choices
    }
}

impl ForgeShell {
    fn run_extension_command(&mut self, command: Command, cx: &mut Context<Self>) {
        let ext = &mut self.ui.extensions;
        let menu = ext.menu.take();
        match command {
            Command::Action(action) => self.extension_action(action, cx),
            Command::Expand(open) => {
                ext.catalog.expanded.fill(open);
                ext.catalog.rebuild();
                ext.heading = None;
                ext.list.handle.set_offset(Default::default());
            }
            Command::Find => ext.find(),
            Command::Reveal => {
                ext.hidden = false;
                ext.catalog.reveal();
                ext.show_selected();
            }
            Command::Filter(filter) if menu == Some(Menu::Catalog) => {
                ext.refine(filter, String::new())
            }
            Command::Filter(filter) => ext.refine(filter, ext.catalog.query.clone()),
        }
    }

    fn confirm_extension(&mut self, accept: bool, cx: &mut Context<Self>) {
        let ext = &mut self.ui.extensions;
        if let Some(Menu::Confirm(change)) = ext.menu.take()
            && accept
            && ext.catalog.item().changes.contains(&change)
        {
            let id = ext.catalog.item().id.clone();
            self.extension_operation(Operation::Change(id, change), cx);
        }
    }

    pub(super) fn extension_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let ext = &mut self.ui.extensions;
        let Some(menu) = ext.menu else { return false };
        if matches!(menu, Menu::Confirm(_)) {
            match key {
                "escape" => ext.menu = None,
                "left" | "right" | "up" | "down" | "tab" => ext.menu_index = 1 - ext.menu_index,
                "enter" | "space" => {
                    let accept = ext.menu_index == 1;
                    self.confirm_extension(accept, cx);
                }
                _ => return false,
            }
            return true;
        }
        let choices = ext.commands(menu);
        let len = choices.len();
        match key {
            "escape" => ext.menu = None,
            "up" => ext.menu_index = (ext.menu_index + len - 1) % len,
            "down" | "tab" => ext.menu_index = (ext.menu_index + 1) % len,
            "home" => ext.menu_index = 0,
            "end" => ext.menu_index = len - 1,
            "enter" | "space" => {
                if let Some((_, cmd)) = choices.get(ext.menu_index) {
                    self.run_extension_command(*cmd, cx)
                }
            }
            _ => return false,
        }
        true
    }

    fn extension_confirmation(
        &self,
        u: &Ui,
        change: Change,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let ext = &self.ui.extensions;
        let item = ext.catalog.item();
        let uninstall = change == Change::Uninstall;
        let description = if uninstall {
            "Remove this extension from all projects in this profile? Open documents and Assistant drafts will be kept.".into()
        } else {
            let Some(l) = ext.catalog.entry().and_then(|entry| entry.latest()) else {
                return col().id("unavailable-extension");
            };
            format!(
                "Download v{} ({} bytes) from {} on GitHub for all projects in this profile? The package contains plain text. Nothing runs automatically.",
                l.metadata.version,
                l.bytes,
                forge_extensions::CATALOG_REPOSITORY
            )
        };
        let mut buttons = row().gap(u.p(10.)).justify_end();
        for (i, label) in ["Cancel", change.label()].into_iter().enumerate() {
            let selected = i == ext.menu_index;
            buttons = buttons.child(
                u.hit(format!("extension-confirm-{i}"), cx, move |s, cx| {
                    s.confirm_extension(i == 1, cx)
                })
                .aria_label(label)
                .aria_selected(selected)
                .role(gpui::Role::Button)
                .px(u.p(17.))
                .h(u.p(35. * u.type_scale))
                .border_2()
                .border_color(if selected {
                    u.border_focus
                } else {
                    u.hairline()
                })
                .when(selected, |d| d.bg(u.select()))
                .child(
                    u.label(
                        label,
                        14.,
                        if i == 1 && uninstall {
                            u.status_error
                        } else {
                            u.text_primary
                        },
                    )
                    .font_weight(FontWeight::SEMIBOLD),
                ),
            );
        }
        let title = format!("{} {}?", change.label(), item.name);
        col()
            .id("extension-confirmation")
            .role(gpui::Role::Dialog)
            .aria_label(title.clone())
            .w(u.p(430. * u.type_scale))
            .rounded(u.p(17.))
            .shadow_lg()
            .border_1()
            .border_color(u.hairline())
            .bg(u.bg_elevated)
            .p(u.p(24.))
            .gap(u.p(12.))
            .occlude()
            .child(
                details::paragraph(u, title)
                    .text_size(u.p(18. * u.type_scale))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(u.text_primary),
            )
            .child(u.sub(item.id.clone()))
            .child(details::paragraph(u, description))
            .child(buttons.mt(u.p(8.)))
    }

    pub(super) fn extension_menu(
        &self,
        u: &Ui,
        layout: view::Layout,
        menu: Menu,
        cx: &mut Context<Self>,
    ) -> Div {
        let ext = &self.ui.extensions;
        let overlay =
            div()
                .absolute()
                .inset_0()
                .occlude()
                .child(div().absolute().inset_0().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, _, cx| {
                        s.ui.extensions.menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ));
        if let Menu::Confirm(change) = menu {
            return overlay
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui::black().opacity(0.25))
                .child(self.extension_confirmation(u, change, cx));
        }
        let width = 236. * u.type_scale;
        let position = match menu {
            Menu::Catalog | Menu::Filters => layout.rail + layout.catalog - 18. - width,
            _ => u.width - width - 20.,
        };
        let top = match menu {
            Menu::Filters => 69. + 35. * u.type_scale,
            _ => 52.,
        };
        let mut panel = col()
            .absolute()
            .left(u.p(position.max(8.)))
            .top(u.p(top))
            .w(u.p(width))
            .rounded(u.p(12.))
            .shadow_lg()
            .border_1()
            .border_color(u.border_subtle)
            .bg(u.bg_elevated)
            .p(u.p(6.))
            .occlude();
        if menu == Menu::Manage {
            panel = panel
                .child(
                    u.sub(ext.catalog.item().name.clone())
                        .mx(u.p(10.))
                        .my(u.p(7.)),
                )
                .child(u.line().mb(u.p(4.)));
        }
        for (i, (label, cmd)) in ext.commands(menu).into_iter().enumerate() {
            let checked = matches!(cmd,Command::Filter(f) if menu == Menu::Filters && f == ext.catalog.filter);
            let external = matches!(
                cmd,
                Command::Action(Action::Source | Action::Contribute | Action::Suggest)
            );
            if (menu == Menu::Filters && i == 6)
                || (menu == Menu::Catalog && label == Action::Contribute.resource())
            {
                panel = panel.child(u.line().my(u.p(4.)));
            }
            panel = panel.child(
                u.choice(
                    format!("extension-choice-{i}"),
                    (i == ext.menu_index).then(|| u.select()),
                    cx,
                    move |s, cx| s.run_extension_command(cmd, cx),
                )
                .h(u.p(32. * u.type_scale))
                .px(u.p(10.))
                .aria_label(label)
                .role(gpui::Role::MenuItem)
                .aria_selected(i == ext.menu_index)
                .child(u.text(label))
                .child(space())
                .when(checked, |d| d.child(u.mark("check", 15., u.active())))
                .when(external, |d| {
                    d.child(u.mark("arrow-out", 14., u.text_secondary))
                }),
            );
        }
        overlay.child(panel)
    }
}
