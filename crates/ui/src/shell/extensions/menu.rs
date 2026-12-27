use super::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Menu {
    Catalog,
    Filters,
    Manage,
    Details,
}

#[derive(Clone, Copy)]
enum Command {
    Filter(Filter),
    Expand(bool),
    Change(Change),
    Find,
    Settings,
    CopySample,
    CopySettings,
    CopyId,
    CopyListing,
    Reveal,
}

impl Extensions {
    pub(super) fn show_menu(&mut self, menu: Menu) {
        self.menu = Some(menu);
        self.focus = Some(false);
        self.menu_index = if menu == Menu::Filters {
            Filter::ALL
                .iter()
                .position(|f| *f == self.catalog.filter)
                .unwrap_or(0)
        } else {
            0
        };
    }

    fn commands(&self, menu: Menu) -> Vec<(&'static str, Command)> {
        let mut choices = vec![];
        match menu {
            Menu::Catalog => {
                choices.push(("Search extensions", Command::Find));
                choices.push(("Expand all groups", Command::Expand(true)));
                choices.push(("Collapse all groups", Command::Expand(false)));
                choices.push(("Show selected extension", Command::Reveal));
            }
            Menu::Filters => {
                choices.extend(Filter::ALL.map(|f| (f.label(), Command::Filter(f))));
            }
            Menu::Manage | Menu::Details => {
                if menu == Menu::Manage {
                    if let Some(state) = self.catalog.installed[self.catalog.selected()] {
                        if !state.current {
                            choices.push(("Update", Command::Change(Change::Update)));
                        }
                        choices.push((
                            if state.enabled { "Disable" } else { "Enable" },
                            Command::Change(Change::Toggle),
                        ));
                        choices.push(("Uninstall", Command::Change(Change::Uninstall)));
                    } else {
                        choices.push(("Install", Command::Change(Change::Install)));
                    }
                } else {
                    choices.push(("Show in catalog", Command::Reveal));
                    choices.push(("Copy extension details", Command::CopyListing));
                }
                choices.push(("Workspace settings", Command::Settings));
                choices.push(("Copy example", Command::CopySample));
                choices.push(("Copy preview settings", Command::CopySettings));
                choices.push(("Copy extension ID", Command::CopyId));
            }
        }
        choices
    }
}

impl ForgeShell {
    pub(super) fn copy_extension(&mut self, cx: &mut Context<Self>) {
        let item = LISTINGS[self.ui.extensions.catalog.selected()];
        self.extension_copy(
            format!(
                "{} by {} ({})\n{}\nFORGE local preview",
                item.name, item.publisher, item.id, item.description
            ),
            "Copied",
            cx,
        );
    }

    fn run_extension_command(&mut self, command: Command, cx: &mut Context<Self>) {
        let ext = &mut self.ui.extensions;
        ext.menu = None;
        let i = ext.catalog.selected();
        match command {
            Command::Change(change) => self.change_extension(i, change, cx),
            Command::Settings => ext.workspace_settings(),
            Command::CopySample => {
                let sample = ext.sample();
                self.extension_copy(sample, "Copied", cx);
            }
            Command::CopySettings => {
                let item = ext.listing();
                let settings = ext.settings();
                let data = serde_json::json!({
                    (item.setting_key(0)): settings[0],
                    (item.setting_key(1)): settings[1],
                });
                self.extension_copy(data.to_string(), "Copied", cx);
            }
            Command::CopyId => self.extension_copy(LISTINGS[i].id.into(), "Copied", cx),
            Command::CopyListing => self.copy_extension(cx),
            Command::Expand(open) => {
                ext.catalog.expanded.fill(open);
                ext.heading = None;
                ext.list.scroll_to_top_of_item(0);
            }
            Command::Find => ext.find(),
            Command::Reveal => {
                ext.hidden = false;
                ext.catalog.reveal();
                ext.show_selected();
            }
            Command::Filter(filter) => ext.refine(filter, ext.catalog.query.clone()),
        }
    }

    pub(super) fn extension_menu_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let ext = &mut self.ui.extensions;
        let Some(menu) = ext.menu else { return false };
        let choices = ext.commands(menu);
        let len = choices.len();
        match key {
            "escape" => ext.menu = None,
            "up" => ext.menu_index = (ext.menu_index + len - 1) % len,
            "down" | "tab" => ext.menu_index = (ext.menu_index + 1) % len,
            "enter" | "space" => {
                let cmd = choices[ext.menu_index].1;
                self.run_extension_command(cmd, cx)
            }
            _ => return false,
        }
        true
    }

    pub(super) fn extension_menu(
        &self,
        u: &Ui,
        layout: view::Layout,
        menu: Menu,
        cx: &mut Context<Self>,
    ) -> Div {
        let ext = &self.ui.extensions;
        let width = 234. * u.type_scale;
        let position = match menu {
            Menu::Catalog | Menu::Filters => layout.rail + layout.catalog - 20. - width,
            _ => u.width - width - 20.,
        };
        let top = match menu {
            Menu::Filters => 69. + 35. * u.type_scale,
            Menu::Manage => 145.,
            _ => 52.,
        };
        let mut panel = col()
            .absolute()
            .left(u.p(position))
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
                    u.sub(LISTINGS[ext.catalog.selected()].name)
                        .mx(u.p(10.))
                        .my(u.p(7.)),
                )
                .child(u.line().mb(u.p(4.)));
        }
        for (i, (label, cmd)) in ext.commands(menu).into_iter().enumerate() {
            let checked = matches!(cmd,Command::Filter(f) if f == ext.catalog.filter);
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
                .child(u.text(label))
                .child(space())
                .when(checked, |d| d.child(u.mark("check", 15., u.active()))),
            );
        }
        // Catch the dismissal click so it cannot also trigger a control below.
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
            ))
            .child(panel)
    }
}
