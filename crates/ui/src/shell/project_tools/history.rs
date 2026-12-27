//! A bounded, in-memory command history. Leaving the project drops it.
use super::*;

#[derive(Default)]
pub(super) struct History {
    entries: std::collections::VecDeque<String>,
    cursor: usize,
    pending: String,
    previous: Option<String>,
    input: Option<gpui::EntityId>,
}

impl History {
    pub fn push(&mut self, command: &str) {
        if self.entries.front().is_none_or(|value| value != command) {
            self.entries.push_front(command.into());
            self.entries.truncate(64);
        }
        self.cursor = 0;
        self.previous = None;
        self.pending.clear();
    }

    fn recall(&mut self, current: &str, forward: bool) -> Option<String> {
        if self.previous.as_deref() != Some(current) {
            self.cursor = 0;
        }
        if self.cursor == 0 {
            self.pending = current.into();
        }
        let next = if forward {
            self.cursor.saturating_sub(1)
        } else {
            (self.cursor + 1).min(self.entries.len())
        };
        if next == self.cursor {
            return None;
        }
        self.cursor = next;
        let value = if next == 0 {
            &self.pending
        } else {
            &self.entries[next - 1]
        };
        self.previous = Some(value.clone());
        self.previous.clone()
    }
}

impl ForgeShell {
    pub(in crate::shell) fn recall_command(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = if self.ui.sheet == Some(Sheet::Run) {
            self.ui.field.as_ref()
        } else {
            self.project.input.as_ref()
        };
        let Some(input) = input else { return };
        let history = &mut self.project.history;
        if history.input != Some(input.entity_id()) {
            history.input = Some(input.entity_id());
            history.previous = None;
        }
        let current = input.read(cx).text().to_string();
        let Some(value) = history.recall(&current, forward) else {
            return;
        };
        input.update(cx, |field, cx| {
            let end = field.text().len();
            field.set_selected_range(0..end, cx);
            field.replace(value, window, cx);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn navigating_back_to_the_current_command_keeps_the_partial_line() {
        let mut history = History::default();
        history.push("one");
        history.push("two");
        history.push("two");
        assert_eq!(history.recall("pending", false).unwrap(), "two");
        assert_eq!(history.recall("two", false).unwrap(), "one");
        assert_eq!(history.recall("one", false), None);
        assert_eq!(history.recall("one", true).unwrap(), "two");
        assert_eq!(history.recall("two", true).unwrap(), "pending");
        assert_eq!(history.recall("pending", true), None);
        assert_eq!(history.recall("pending", false).unwrap(), "two");
        assert_eq!(history.recall("two + edits", false).unwrap(), "two");
        assert_eq!(history.recall("two", true).unwrap(), "two + edits");
        for i in 0..100 {
            history.push(&format!("item {i}"))
        }
        assert_eq!(history.entries.len(), 64);
        assert_eq!(history.recall("", false).unwrap(), "item 99");
    }
}
