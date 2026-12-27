use super::*;
use gpui::{ObjectFit, StyledImage};
use std::{collections::HashMap, path::Path};

/// Drafts survive project switches within this window. No agent is started.
#[derive(Default)]
pub(super) struct Drafts(HashMap<Option<PathBuf>, Vec<String>>);

impl Drafts {
    pub fn for_project(&self, root: &Option<PathBuf>) -> &[String] {
        self.0.get(root).map_or(&[], Vec::as_slice)
    }

    pub fn save(&mut self, root: &Option<PathBuf>, index: Option<usize>, draft: String) {
        let drafts = self.0.entry(root.clone()).or_default();
        if let Some(index) = index {
            if let Some(old) = drafts.get_mut(index) {
                *old = draft;
            }
        } else {
            drafts.push(draft);
        }
    }
}

impl ForgeShell {
    pub(super) fn edit_mission(&mut self, index: usize) {
        let Some(draft) = self
            .ui
            .missions
            .for_project(&self.workspace.root)
            .get(index)
            .cloned()
        else {
            return;
        };
        self.open(Some(Sheet::EditMission(index)));
        self.ui.draft = draft;
    }

    pub(super) fn draft_row(
        &self,
        u: &Ui,
        index: usize,
        draft: &str,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        u.hit(format!("draft-{index}"), cx, move |s, _| {
            s.edit_mission(index)
        })
        .h(u.p(43.))
        .px(u.p(10.))
        .gap(u.p(10.))
        .flex_none()
        .aria_label(format!("Edit {draft}"))
        .tooltip(u.hint(draft.to_owned()))
        .child(u.mark("circle", 16., u.text_secondary))
        .child(u.text(draft.to_owned()).flex_1())
        .child(u.sub("Draft"))
        .child(u.icon("pencil", 15.))
    }

    pub(super) fn mission_control(&self, u: &Ui, width: f32, cx: &mut Context<Self>) -> Div {
        let collaborators = self.workspace.root.is_none() && width > 1150.;
        let width = (width - if collaborators { 290. } else { 0. }).min(1050.);
        let narrow = width < 870. * u.type_scale;
        let compact = u.height < 780.;
        let drafts = self.ui.missions.for_project(&self.workspace.root);
        let mut recent = col().flex_1().gap(u.p(3.)).child(
            row()
                .h(u.p(44.))
                .child(u.title("Open files"))
                .child(space())
                .child(
                    u.hit("show-files", cx, |s, _| s.switch_picker(Sheet::Tabs))
                        .p(u.p(6.))
                        .tooltip(u.hint("Open tabs  ·  Ctrl Shift E"))
                        .child(u.label("Show all", 13., u.accent_primary)),
                ),
        );
        if self.workspace.tabs.is_empty() {
            recent = recent.child(u.sub("Select a file in Projects.").py(u.p(12.)));
        }
        for (i, tab) in self.workspace.tabs.iter().enumerate().rev().take(8) {
            recent = recent.child(
                u.hit(format!("recent-tab-{i}"), cx, move |s, cx| {
                    s.workspace.select_tab(i);
                    s.run_command("env.editor", cx);
                })
                .h(u.p(44.))
                .px(u.p(7.))
                .gap(u.p(10.))
                .tooltip(u.hint(tab.description()))
                .child(u.document(&tab.path, 23.))
                .child(u.text(tab.name()).text_ellipsis_middle().flex_1())
                .when(tab.dirty, |d| d.child(u.dot(6., u.accent_primary)))
                .when(!narrow, |d| d.child(u.sub(tab.language())))
                .child(u.icon("right", 12.)),
            );
        }
        let mut activity = col().flex_1().gap(u.p(3.)).child(
            row()
                .h(u.p(44.))
                .child(u.title("Activity"))
                .child(space())
                .child(
                    u.button("activity", "history", cx, |s, _| {
                        s.open(Some(Sheet::Notifications))
                    })
                    .tooltip(u.hint("View notifications")),
                ),
        );
        let activity_row = |glyph: &str, label: String, detail: String| {
            row()
                .h(u.p(44.))
                .gap(u.p(10.))
                .child(u.icon(glyph, 17.))
                .child(u.text(label).flex_1())
                .child(
                    u.sub(detail)
                        .text_ellipsis_middle()
                        .max_w(u.p(width * 0.18)),
                )
        };
        if !self.project.last_command.is_empty() {
            activity = activity.child(activity_row(
                "log",
                self.project.last_command.clone(),
                if self.project.running.is_some() {
                    "Running".into()
                } else {
                    "Terminal".into()
                },
            ));
        }
        if !self.project.branch.is_empty() {
            activity = activity.child(activity_row(
                "branch",
                self.project.status.clone(),
                self.branch_name(),
            ));
        }
        for event in self.core.lock().notifications().iter().rev().take(5) {
            let icon = match event.level {
                NotificationLevel::Info => "info",
                NotificationLevel::Warning => "warning",
                NotificationLevel::Success => "success",
                NotificationLevel::Error => "error",
            };
            activity = activity.child(activity_row(
                icon,
                event.title.clone(),
                event
                    .created_at
                    .with_timezone(&chrono::Local)
                    .format("%H:%M")
                    .to_string(),
            ));
        }
        let mut actions = row().w_full().flex_none().gap(u.p(12.));
        for (icon, title, detail) in [
            ("folder", "Files", "Browse project"),
            ("ai", "Assistant", "Open chat"),
            ("team", "Team chat", "Open channels"),
            ("branch", "Changes", "Source control"),
        ] {
            actions = actions.child(
                u.hit(format!("overview-{icon}"), cx, move |s, cx| match icon {
                    "team" => s.run_command("env.collaboration", cx),
                    "folder" => {
                        s.run_command("env.editor", cx);
                        s.browse(PathBuf::new(), cx);
                    }
                    "ai" => s.run_command("env.ai", cx),
                    _ => s.git_status(cx),
                })
                .flex_1()
                .min_w_0()
                .gap(u.p(12.))
                .h(u.p(if compact { 68. } else { 77. }))
                .px(u.p(if narrow { 8. } else { 14. }))
                .rounded(u.p(12.))
                .bg(u.bg_canvas)
                .border_1()
                .border_color(u.hairline())
                .when(narrow, |d| d.flex_col().justify_center().gap(u.p(6.)))
                .child(u.icon(icon, if compact { 20. } else { 23. }))
                .child(
                    col()
                        .gap(u.p(3.))
                        .child(u.text(title).font_weight(FontWeight::SEMIBOLD))
                        .when(!narrow, |d| d.child(u.sub(detail))),
                ),
            );
        }
        let hero = row()
            .w_full()
            .flex_none()
            .gap(u.p(24.))
            .h(u.p(if narrow { 165. } else { 192. }))
            .when(self.workspace.is_sierra(), |d| {
                d.child(
                    img(if u.light() {
                        "alpine.webp"
                    } else {
                        "alpine-night.webp"
                    })
                    .h_full()
                    .flex_none()
                    .w(u.p(if narrow { 176. } else { 286. }))
                    .rounded(u.p(14.))
                    .object_fit(ObjectFit::Cover),
                )
            })
            .when(!self.workspace.is_sierra(), |d| {
                d.child(
                    row()
                        .flex_none()
                        .w(u.p(if narrow { 130. } else { 200. }))
                        .h_full()
                        .rounded(u.p(14.))
                        .justify_center()
                        .bg(u.bg_rail)
                        .child(u.folder(Path::new(""), false, 99.)),
                )
            })
            .child(
                col()
                    .flex_1()
                    .gap(u.p(if compact { 4. } else { 7. }))
                    .child(
                        row()
                            .gap(u.p(6.))
                            .when(self.project.branch.is_empty(), |d| {
                                d.child(u.icon("project", 16.))
                                    .child(u.sub("Local project"))
                            })
                            .when(!self.project.branch.is_empty(), |d| {
                                d.child(u.icon("branch", 15.))
                                    .child(u.sub(self.branch_name()).text_ellipsis_middle())
                            }),
                    )
                    .child(
                        u.label(
                            self.workspace.name(),
                            if narrow { 25. } else { 30. },
                            u.text_primary,
                        )
                        .text_ellipsis_middle()
                        .font_weight(FontWeight::BOLD),
                    )
                    .child(
                        u.sub(if self.workspace.is_sierra() {
                            "A pocket trail guide for the Sierra Nevada.".into()
                        } else {
                            self.workspace
                                .root
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_else(|| "Sample workspace".to_owned())
                        })
                        .text_ellipsis_start(),
                    )
                    .child(
                        row().mt(u.p(6.)).child(
                            u.hit("resume", cx, |s, cx| s.run_command("env.editor", cx))
                                .gap(u.p(8.))
                                .px(u.p(13.))
                                .h(u.p(32.))
                                .bg(u.select())
                                .child(u.mark("editor", 17., u.active()))
                                .child(
                                    u.label("Open editor", 13., u.active())
                                        .font_weight(FontWeight::SEMIBOLD),
                                ),
                        ),
                    ),
            );
        let body = col()
            .flex_none()
            .w(u.p(width))
            .px(u.p(if narrow { 24. } else { 46. }))
            .py(u.p(if compact { 16. } else { 28. }))
            .gap(u.p(if compact { 14. } else { 22. }))
            .child(
                row()
                    .gap(u.p(9.))
                    .child(
                        u.label(
                            "Mission Control",
                            if narrow { 21. } else { 23. },
                            u.text_primary,
                        )
                        .font_weight(FontWeight::BOLD),
                    )
                    .child(space())
                    .child(
                        u.button("monitor", "pulse", cx, |s, _| s.open(Some(Sheet::Metrics)))
                            .tooltip(u.hint("System monitor")),
                    )
                    .child(
                        u.hit("missions", cx, |s, _| s.open(Some(Sheet::Missions)))
                            .gap(u.p(6.))
                            .p(u.p(7.))
                            .child(u.icon("circle", 16.))
                            .child(u.text("Drafts")),
                    )
                    .child(
                        u.hit("new-mission", cx, |s, _| s.open(Some(Sheet::NewMission)))
                            .p(u.p(7.))
                            .gap(u.p(6.))
                            .bg(u.hover())
                            .child(u.icon("plus", 16.))
                            .child(u.text("New mission")),
                    ),
            )
            .child(hero)
            .child(actions)
            .when(!drafts.is_empty(), |d| {
                let section = col().flex_none().gap(u.p(4.)).child(
                    row()
                        .h(u.p(33.))
                        .gap(u.p(9.))
                        .child(u.title("Mission drafts"))
                        .child(u.sub("This session"))
                        .child(space())
                        .when(drafts.len() > 3, |r| {
                            r.child(
                                u.hit("all-drafts", cx, |s, _| s.open(Some(Sheet::Missions)))
                                    .p(u.p(6.))
                                    .child(u.label("Show all", 13., u.accent_primary)),
                            )
                        }),
                );
                let mut items = u.card().p(u.p(4.));
                for (i, draft) in drafts.iter().enumerate().rev().take(3) {
                    items = items.child(self.draft_row(u, i, draft, cx));
                }
                d.child(section.child(items))
            })
            .child(u.line())
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(u.p(if narrow { 22. } else { 34. }))
                    .child(recent)
                    .child(activity),
            );
        row()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(u.bg_surface)
            .child(
                col()
                    .relative()
                    .flex_1()
                    .h_full()
                    .overflow_hidden()
                    .child(
                        col()
                            .id("mission-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.ui.mission_scroll)
                            .items_center()
                            .child(body),
                    )
                    .child(gpui_component::scroll::Scrollbar::vertical(
                        &self.ui.mission_scroll,
                    )),
            )
            .when(collaborators, |d| {
                d.child(u.separator().h_full())
                    .child(self.collaboration(u, false, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editing_a_mission_keeps_the_other_projects_drafts_intact() {
        let mut drafts = Drafts::default();
        let a = Some(PathBuf::from("alpha"));
        let b = Some(PathBuf::from("beta"));
        drafts.save(&a, None, "Plan a route".into());
        drafts.save(&b, None, "Create the map".into());
        drafts.save(&a, Some(0), "Plan a loop".into());
        assert_eq!(drafts.for_project(&a), ["Plan a loop"]);
        assert_eq!(drafts.for_project(&b), ["Create the map"]);
        assert!(drafts.for_project(&None).is_empty());
    }
}
