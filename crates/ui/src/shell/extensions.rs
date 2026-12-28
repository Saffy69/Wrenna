//! Native extension browser. The activity rail and catalog are independent of
//! the file tree, including Ctrl B, so changing views preserves the editor.
use super::*;
use actions::{Action, Content, Section};
use catalog::{Catalog, Change, Filter, Group, Row, Snapshot};
use gpui::{AppContext, Entity, Keystroke, ScrollAnchor, ScrollHandle, ScrollStrategy};
use gpui_component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp, Search};
use gpui_component::scroll::Scrollbar;
use menu::Menu;
use worker::{Operation, Worker};

mod actions;
mod catalog;
mod details;
mod menu;
mod preferences;
mod sample;
mod view;
mod worker;

#[derive(Default)]
pub(super) struct Extensions {
    catalog: Catalog,
    section: Section,
    worker: Worker,
    preferences: preferences::Preferences,
    example: sample::Sample,
    hidden: bool,
    list: view::List,
    viewport: f32,
    details: ScrollHandle,
    input: Option<Entity<InputState>>,
    searching: bool,
    focus: Option<bool>,
    heading: Option<Group>,
    action: Option<Action>,
    anchor: Option<ScrollAnchor>,
    copied: bool,
    copy_task: Option<gpui::Task<()>>,
    menu: Option<Menu>,
    menu_index: usize,
}

impl Extensions {
    pub(super) fn toggle_catalog(&mut self) {
        self.hidden = !self.hidden;
        self.menu = None;
        self.focus = Some(false);
    }

    fn find(&mut self) {
        self.worker.clear_success();
        self.clear_action();
        self.hidden = false;
        self.focus = Some(true);
        self.menu = None;
    }

    fn refine(&mut self, filter: Filter, query: String) {
        self.worker.clear_success();
        self.clear_action();
        self.catalog.refine(filter, query);
        self.example = Default::default();
        self.heading = None;
        self.list.handle.set_offset(Default::default());
        if !self.catalog.filtered() {
            self.reveal_row();
        }
        self.details.scroll_to_top_of_item(0);
    }

    fn clear(&mut self) {
        self.refine(Filter::All, String::new());
    }

    fn escape(&mut self) {
        if self.menu.take().is_some() {
            return;
        }
        if self.action.is_some() {
            self.clear_action();
            self.details.scroll_to_top_of_item(0);
        } else if self.catalog.filtered() || !self.catalog.query.is_empty() {
            self.clear();
        } else {
            self.focus = Some(false);
            self.heading = None;
        }
    }

    fn show_selected(&mut self) {
        self.clear_action();
        self.heading = None;
        self.example = Default::default();
        self.details.scroll_to_top_of_item(0);
        self.reveal_row();
    }

    fn reveal_row(&self) {
        let item = Row::Item(self.catalog.group, self.catalog.selected());
        if let Some(i) = self.catalog.rows.iter().position(|r| *r == item) {
            self.list.handle.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }

    fn navigate(&mut self, back: bool) {
        self.worker.clear_success();
        if self.catalog.can_navigate(back) {
            self.catalog.navigate(back);
            self.show_selected();
            self.focus = Some(false);
        }
    }

    fn select(&mut self, group: Group, index: usize) {
        self.worker.clear_success();
        self.catalog.select(group, index);
        self.show_selected();
        self.focus = Some(false);
    }

    fn toggle_group(&mut self, group: Group) {
        self.clear_action();
        let open = &mut self.catalog.expanded[group as usize];
        *open = !*open;
        self.catalog.rebuild();
        self.heading = Some(group);
        self.focus = Some(false);
    }

    fn move_selection(&mut self, key: &str) {
        self.worker.clear_success();
        self.clear_action();
        let model = &self.catalog;
        let rows = &model.rows;
        // Arrow keys move between items. A folded group still has a stop
        // from which Right can open it, even when every group is folded.
        let mut stops = rows.iter().enumerate().filter(|(_, row)| match row {
            Row::Heading(g, _) => !model.expanded[*g as usize] || self.heading == Some(*g),
            Row::Item(..) => true,
        });
        let current = rows.iter().position(|r| match *r {
            Row::Heading(g, _) => self.heading == Some(g),
            Row::Item(g, i) => self.heading.is_none() && model.selected() == i && model.group == g,
        });
        let target = match key {
            "home" => stops.next(),
            "end" => stops.next_back(),
            "up" => stops.rfind(|(i, _)| current.is_none_or(|p| *i < p)),
            _ => stops.find(|(i, _)| current.is_none_or(|p| *i > p)),
        };
        if let Some((i, &row)) = target {
            match row {
                Row::Item(g, j) => {
                    self.catalog.select(g, j);
                    self.example = Default::default();
                    self.heading = None;
                    self.details.scroll_to_top_of_item(0);
                }
                Row::Heading(g, _) => self.heading = Some(g),
            }
            self.list.handle.scroll_to_item(i, ScrollStrategy::Nearest);
        }
    }
}

impl ForgeShell {
    #[doc(hidden)]
    pub fn selected_extension(&self) -> (&str, &str) {
        let extensions = &self.ui.extensions;
        (&extensions.catalog.item().id, extensions.section.name())
    }

    pub(super) fn prepare_extensions(
        &mut self,
        view: View,
        u: &Ui,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if view == View::Extensions
            && (self.ui.extensions.registry().is_some() || self.ui.extensions.worker.idle())
        {
            self.sync_extension_preferences(cx);
        }
        let ext = &mut self.ui.extensions;
        if view != View::Extensions || self.ui.sheet.is_some() {
            ext.menu = None;
            ext.focus = None;
            return;
        }
        ext.list.prepare(u, &ext.catalog);
        if let Some(anchor) = &ext.anchor {
            anchor.scroll_to(window, cx);
            cx.on_next_frame(window, |s, _, cx| {
                s.ui.extensions.anchor = None;
                cx.notify();
            });
        }

        let focus = ext.focus.take();
        if focus == Some(false) {
            self.focus_handle.focus(window, cx);
        }
        if ext.hidden {
            return;
        }
        if ext.viewport != u.height {
            ext.viewport = u.height;
            if ext.heading.is_none() {
                ext.reveal_row();
            }
        }
        let input = ext.input.get_or_insert_with(|| {
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("Search extensions")
                    .validate(|value, _| value.len() <= 256)
            });
            cx.subscribe(&input, |s, field, event: &InputEvent, cx| {
                let ext = &mut s.ui.extensions;
                match event {
                    InputEvent::Change => {
                        ext.refine(ext.catalog.filter, field.read(cx).value().to_string())
                    }
                    InputEvent::Focus => ext.searching = true,
                    InputEvent::Blur => ext.searching = false,
                    InputEvent::PressEnter { .. } => {
                        ext.focus = Some(false);
                        ext.show_selected();
                    }
                }
                cx.notify();
            })
            .detach();
            input
        });
        if input.read(cx).value().as_ref() != ext.catalog.query {
            input.update(cx, |field, cx| {
                field.set_value(ext.catalog.query.clone(), window, cx)
            });
        }
        if focus == Some(true) {
            input.update(cx, |field, cx| {
                field.focus(window, cx);
                field.set_selected_range(0..field.text().len(), cx);
            });
        }
    }

    pub(super) fn extension_tab(&mut self, reverse: bool, cx: &mut Context<Self>) {
        if self.ui.extensions.menu.is_some() {
            self.extension_menu_key(if reverse { "up" } else { "down" }, cx);
        } else {
            self.ui.extensions.cycle_action(reverse);
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn extensions_key(
        &mut self,
        key: &Keystroke,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let ctrl = key.modifiers.control || key.modifiers.platform;
        let k = key.key.as_str();
        let ext = &mut self.ui.extensions;
        if ext.menu.is_some() {
            return self.extension_menu_key(k, cx);
        } else if ctrl && !key.modifiers.shift && !key.modifiers.alt && k == "f" {
            ext.find();
        } else if ctrl && !key.modifiers.shift && !key.modifiers.alt && k == "r" {
            if ext.registry().is_some() {
                self.extension_action(Action::Refresh, cx);
            } else {
                self.extension_action(Action::Reload, cx);
            }
        } else if key.modifiers.alt && k == "m" {
            ext.hidden = false;
            ext.show_menu(Menu::Catalog);
        } else if ctrl && !key.modifiers.alt && k == "tab" {
            ext.cycle_section(key.modifiers.shift);
        } else if key.modifiers.alt && k == "f" {
            ext.hidden = false;
            ext.show_menu(Menu::Filters);
        } else if key.modifiers.alt && matches!(k, "left" | "right") {
            ext.navigate(k == "left");
        } else if ctrl || key.modifiers.alt || key.modifiers.shift {
            return false;
        } else if k == "escape" {
            ext.escape();
        } else if ext
            .input
            .as_ref()
            .is_some_and(|f| f.read(cx).focus_handle(cx).is_focused(window))
        {
            return false;
        } else if matches!(k, "pageup" | "pagedown") {
            let scroll = &ext.details;
            let step = scroll.bounds().size.height * if k == "pageup" { 0.88 } else { -0.88 };
            let mut offset = scroll.offset();
            offset.y = (offset.y + step).clamp(-scroll.max_offset().y, px(0.));
            scroll.set_offset(offset);
        } else if matches!(k, "enter" | "space")
            && let Some(action) = ext.action
        {
            self.extension_action(action, cx);
        } else if matches!(k, "enter" | "space") && ext.hidden && !ext.catalog.rows.is_empty() {
            ext.show_menu(Menu::Manage);
        } else if !ext.hidden {
            let group = ext.heading.unwrap_or(ext.catalog.group);
            match k {
                "up" | "down" | "home" | "end" => ext.move_selection(k),
                "left" if ext.catalog.expanded[group as usize] => ext.toggle_group(group),
                "right" if !ext.catalog.expanded[group as usize] => ext.toggle_group(group),
                "right" if ext.heading.is_some() => ext.move_selection("down"),
                "enter" | "space" if ext.heading.is_some() => ext.toggle_group(group),
                "enter" | "space" if !ext.catalog.rows.is_empty() => ext.show_menu(Menu::Manage),
                "/" => ext.find(),
                _ => return false,
            }
        } else {
            return false;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_reopens_folded_groups_and_navigates_back_after_filtering() {
        let mut ext = Extensions::default();
        ext.toggle_group(Group::Available);
        ext.move_selection("home");
        assert_eq!(ext.heading, Some(Group::Available));
        ext.toggle_group(Group::Available);
        ext.move_selection("down");
        assert_eq!(ext.catalog.selected(), 0);
        ext.move_selection("end");
        let end = ext.catalog.item().id.clone();
        ext.refine(Filter::All, "rsfreq".into());
        ext.cycle_section(true);
        assert_eq!(ext.section, Section::Changelog);
        ext.cycle_action(true);
        assert_eq!(ext.action, Some(Action::Suggest));
        ext.navigate(true);
        assert_eq!(ext.catalog.item().id, end);
        assert_eq!(ext.action, None);
        ext.navigate(false);
        assert_eq!(ext.catalog.item().id, "forge.rust-tools");
        ext.toggle_catalog();
        assert!(ext.hidden);
        ext.find();
        assert!(!ext.hidden);
    }

    #[test]
    fn all_external_links_stay_in_the_forge_repository() {
        for listing in forge_extensions::bundled_catalog() {
            let source = Action::Source.url(Some(listing));
            assert!(
                source.starts_with(
                    "https://github.com/Saffy69/Wrenna/blob/main/extensions/packages/"
                )
            );
            assert!(source.ends_with(&format!(
                "/{}/{}.json",
                listing.metadata.id, listing.metadata.version
            )));
            assert_eq!(
                Action::Contribute.url(Some(listing)),
                "https://github.com/Saffy69/Wrenna/blob/main/extensions/README.md"
            );
            assert_eq!(
                Action::Suggest.url(Some(listing)),
                "https://github.com/Saffy69/Wrenna/issues/new?template=extension.yml"
            );
        }
    }
}
