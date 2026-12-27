//! Native extension browser. The activity rail and catalog are independent of
//! the file tree, including Ctrl B, so changing views preserves the editor.
use super::*;
use catalog::{Catalog, Change, Filter, Group, LISTINGS, Listing, Row};
use gpui::{AppContext, Entity, Keystroke, ScrollHandle};
use gpui_component::input::{Escape, Input, InputEvent, InputState, MoveDown, MoveUp, Search};
use gpui_component::scroll::Scrollbar;

mod catalog;
mod details;
mod guide;
mod menu;
mod preview;
mod sample;
mod view;
use menu::Menu;
use preview::{Action, Preview, Section};

#[derive(Default)]
pub(super) struct Extensions {
    catalog: Catalog,
    preview: Preview,
    sample_preferences: forge_storage::sqlite::ExtensionPreferences,
    example: sample::Sample,
    hidden: bool,
    list: ScrollHandle,
    viewport: f32,
    details: ScrollHandle,
    input: Option<Entity<InputState>>,
    searching: bool,
    short_prompt: bool,
    artwork: view::ArtworkCache,
    focus: Option<bool>,
    heading: Option<Group>,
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
        self.clear_action();
        self.hidden = false;
        self.focus = Some(true);
        self.menu = None;
    }

    fn refine(&mut self, filter: Filter, query: String) {
        self.clear_action();
        self.catalog.refine(filter, query);
        self.heading = None;
        self.list.scroll_to_top_of_item(0);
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
        if self.preview.action.is_some() {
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
        self.details.scroll_to_top_of_item(0);
        self.reveal_row();
    }

    fn reveal_row(&self) {
        let item = Row::Item(self.catalog.group, self.catalog.selected());
        if let Some(i) = self.catalog.rows().iter().position(|r| *r == item) {
            self.list.scroll_to_item(i);
        }
    }

    fn navigate(&mut self, back: bool) {
        if self.catalog.can_navigate(back) {
            self.catalog.navigate(back);
            self.show_selected();
            self.focus = Some(false);
        }
    }

    fn select(&mut self, group: Group, index: usize) {
        self.catalog.select(group, index);
        self.show_selected();
        self.focus = Some(false);
    }

    fn toggle_group(&mut self, group: Group) {
        self.clear_action();
        let open = &mut self.catalog.expanded[group as usize];
        *open = !*open;
        self.heading = Some(group);
        self.focus = Some(false);
    }

    fn move_selection(&mut self, key: &str) {
        self.clear_action();
        let model = &self.catalog;
        let rows = model.rows();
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
                    self.heading = None;
                    self.details.scroll_to_top_of_item(0);
                }
                Row::Heading(g, _) => self.heading = Some(g),
            }
            self.list.scroll_to_item(i);
        }
    }
}

impl ForgeShell {
    fn change_extension(&mut self, i: usize, change: Change, _cx: &mut Context<Self>) {
        let ext = &mut self.ui.extensions;
        ext.catalog.change(i, change);
        ext.persist_install(&self.core.lock(), i);
        ext.menu = None;
        ext.focus = Some(false);
        ext.show_selected();
    }

    pub(super) fn prepare_extensions(
        &mut self,
        view: View,
        u: &Ui,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ext = &mut self.ui.extensions;
        if view != View::Extensions || self.ui.sheet.is_some() {
            ext.menu = None;
            ext.focus = None;
            return;
        }
        ext.sync_preview(&self.core.lock(), &self.workspace);
        if let Some(anchor) = &ext.preview.anchor {
            anchor.scroll_to(window, cx);
            cx.on_next_frame(window, |s, _, cx| {
                s.ui.extensions.preview.anchor = None;
                cx.notify();
            });
        }
        ext.artwork.scale = window.scale_factor();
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
                InputState::new(window, cx).placeholder("Search Extensions in Marketplace")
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
        let short = view::Layout::new(u.width, false).catalog < 334. * u.type_scale;
        if short != ext.short_prompt {
            ext.short_prompt = short;
            let label = if short {
                "Search extensions"
            } else {
                "Search Extensions in Marketplace"
            };
            input.update(cx, |field, cx| field.set_placeholder(label, window, cx));
        }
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
        if ctrl && !key.modifiers.shift && !key.modifiers.alt && k == "f" {
            ext.find();
        } else if ext.menu.is_some() {
            return self.extension_menu_key(k, cx);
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
            && let Some(action) = ext.preview.action
        {
            self.extension_action(action, cx);
        } else if matches!(k, "enter" | "space") && ext.hidden {
            ext.show_menu(Menu::Manage);
        } else if !ext.hidden {
            let group = ext.heading.unwrap_or(ext.catalog.group);
            match k {
                "up" | "down" | "home" | "end" => ext.move_selection(k),
                "left" if ext.catalog.expanded[group as usize] => ext.toggle_group(group),
                "right" if !ext.catalog.expanded[group as usize] => ext.toggle_group(group),
                "right" if ext.heading.is_some() => ext.move_selection("down"),
                "enter" | "space" if ext.heading.is_some() => ext.toggle_group(group),
                "enter" | "space" if !ext.catalog.rows().is_empty() => ext.show_menu(Menu::Manage),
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
    fn keyboard_can_reopen_a_folded_catalog_and_browse_to_the_end() {
        let mut ext = Extensions::default();
        ext.catalog.expanded.fill(false);
        ext.move_selection("home");
        assert_eq!(ext.heading, Some(Group::Installed));
        ext.move_selection("down");
        assert_eq!(ext.heading, Some(Group::Updates));
        ext.toggle_group(Group::Updates);
        ext.move_selection("down");
        assert_eq!(ext.catalog.group, Group::Updates);
        assert_eq!(ext.catalog.selected(), 1);
        ext.clear();
        ext.move_selection("end");
        assert_eq!(ext.catalog.selected(), LISTINGS.len() - 1);
        ext.toggle_catalog();
        assert!(ext.hidden);
        ext.find();
        assert!(!ext.hidden);
        assert_eq!(ext.catalog.selected(), LISTINGS.len() - 1);
    }
}
