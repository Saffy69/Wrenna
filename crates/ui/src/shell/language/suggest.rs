//! Suggestions from the server. They're asked for once per word, unless the
//! server says that a longer one can have other results, and filtered here
//! while the word grows.
use super::*;
use forge_lsp::Completions;
use gpui_component::input::Rope;
use lsp_types::{CompletionItem, CompletionTextEdit, InsertTextFormat, TextEdit};
use snippets::{Expansion, parse};
use std::{collections::HashSet, ops::Range};

/// Show local suggestions if the server takes longer than this. Any sooner
/// and the menu would change right after it opened.
const PATIENCE: Duration = Duration::from_millis(120);
const MAX_SHOWN: usize = 100;

#[derive(Default)]
pub(super) struct Suggestions {
    tab: Option<Uuid>,
    /// Where the word starts, and the cursor when the server was asked.
    start: usize,
    asked: usize,
    items: Vec<CompletionItem>,
    incomplete: bool,
    request: Option<gpui::Task<()>>,
}

/// Find the typed letters in this order, either at the starts of words only or
/// anywhere. The first one always starts a word: "map" isn't about `remap`.
fn matches(typed: &str, text: &str, strict: bool, mut hit: impl FnMut(Range<usize>)) -> bool {
    let mut wanted = typed.chars().flat_map(char::to_lowercase).peekable();
    let (mut started, mut follows, mut previous) = (false, false, None::<char>);
    let mut chars = text.char_indices().peekable();
    while let (Some((at, c)), Some(next)) = (chars.next(), wanted.peek()) {
        // As in `read_line`, `readLine` and `HTMLElement`.
        let acronym = !chars.peek().is_some_and(|(_, c)| c.is_lowercase());
        let starts = previous.is_none_or(|p| {
            !p.is_alphanumeric() || (c.is_uppercase() && !(p.is_uppercase() && acronym))
        });
        follows =
            c.to_lowercase().next() == Some(*next) && (starts || follows || (started && !strict));
        if follows {
            wanted.next();
            started = true;
            hit(at..at + c.len_utf8());
        }
        previous = Some(c);
    }
    wanted.peek().is_none()
}

/// Lower is better: the same start, the same start in another case, the
/// starts of words, and anything else that has the letters in this order.
fn rank(typed: &str, text: &str) -> Option<u8> {
    let mut chars = text.chars();
    let mut same = |c: char| {
        chars
            .next()
            .is_some_and(|t| t.to_lowercase().eq(c.to_lowercase()))
    };
    if text.starts_with(typed) {
        Some(0)
    } else if typed.chars().all(&mut same) {
        Some(1)
    } else if matches(typed, text, true, |_| ()) {
        Some(2)
    } else {
        matches(typed, text, false, |_| ()).then_some(3)
    }
}

/// The letters that made the menu show this suggestion.
pub(super) fn highlight(typed: &str, item: &CompletionItem) -> Vec<Range<usize>> {
    let name = name(&item.label);
    let skipped = item.label.len() - name.len();
    for strict in [true, false] {
        let mut found = vec![];
        let hit = |at: Range<usize>| found.push(at.start + skipped..at.end + skipped);
        if matches(typed, name, strict, hit) {
            return found;
        }
    }
    vec![]
}

/// Members can come with their dot, and attributes with a hash.
fn name(text: &str) -> &str {
    text.trim_start_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
}

fn filter_text(item: &CompletionItem) -> &str {
    item.filter_text.as_deref().unwrap_or(&item.label)
}

/// The best suggestions for this word, by their index.
fn best(items: &[CompletionItem], typed: &str) -> Vec<usize> {
    let mut found: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| {
            let rank = rank(typed, name(filter_text(item)))?;
            let order = item.sort_text.as_deref().unwrap_or(&item.label);
            Some((rank, item.preselect != Some(true), order, i))
        })
        .collect();
    found.sort_unstable();
    // A word that is complete can only become a longer one. Anything else
    // would keep the menu open, and Enter from starting a new line.
    if let Some((0, .., i)) = found.first()
        && name(filter_text(&items[*i])) == typed
    {
        found.retain(|(rank, ..)| *rank < 2);
    }
    found.truncate(MAX_SHOWN);
    found.into_iter().map(|(.., i)| i).collect()
}

/// What the menu shows, and what accepting it does.
fn present(
    text: &Rope,
    found: &Suggestions,
    cursor: usize,
    typed: &str,
) -> Vec<(CompletionItem, Expansion)> {
    let row = text.offset_to_point(cursor).row;
    let indent: String = text
        .chars_at(text.line_start_offset(row))
        .take(128)
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let mut inserted = HashSet::new();
    let shown = best(&found.items, typed).into_iter().map(|index| {
        let item = &found.items[index];
        let edit = item.text_edit.as_ref().map(|edit| match edit {
            CompletionTextEdit::Edit(edit) => (&edit.range, &edit.new_text),
            CompletionTextEdit::InsertAndReplace(edit) => (&edit.insert, &edit.new_text),
        });
        let (mut range, new_text) = match edit {
            Some((range, new_text)) => {
                let start = text.position_to_offset(&range.start);
                // The range is from before the rest of the word was typed.
                let end = text.position_to_offset(&range.end) + cursor;
                let end = end.saturating_sub(found.asked);
                (start.min(cursor)..end.clamp(cursor, text.len()), new_text)
            }
            None => {
                let plain = item.insert_text.as_ref().unwrap_or(&item.label);
                (found.start..cursor, plain)
            }
        };
        let snippet = item.insert_text_format == Some(InsertTextFormat::SNIPPET);
        let build = |start: usize, before: &str| {
            let new_text = format!("{before}{new_text}");
            if snippet {
                return parse(&new_text, &indent, start);
            }
            let text = new_text.replace('\n', &format!("\n{indent}"));
            Expansion {
                finish: start + text.len(),
                text,
                start,
                fields: vec![],
                source: None,
            }
        };
        let word = range.start;
        let mut expansion = build(word, "");
        // One name from several modules inserts the same text, and then the
        // edit alone doesn't tell which one was accepted. Replacing a few
        // characters before it with themselves does.
        while !inserted.insert((range.start, expansion.text.clone())) {
            let Some(c) = text.chars_at(range.start).reversed().next() else {
                break;
            };
            range.start -= c.len_utf8();
            let before = text.slice(range.start..word).to_string();
            expansion = build(range.start, &before);
        }
        expansion.source = Some(index);
        let details = item.label_details.as_ref();
        let parts = [
            details.and_then(|d| d.detail.as_deref()),
            details.and_then(|d| d.description.as_deref()),
            item.detail.as_deref().filter(|_| details.is_none()),
        ];
        let parts = parts.into_iter().flatten().map(str::trim);
        let detail: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
        let shown = CompletionItem {
            label: item.label.clone(),
            detail: (!detail.is_empty()).then(|| detail.join("  ")),
            kind: item.kind,
            documentation: item.documentation.clone(),
            deprecated: item.deprecated,
            filter_text: item.filter_text.clone(),
            text_edit: Some(CompletionTextEdit::Edit(TextEdit::new(
                lsp_types::Range::new(
                    text.offset_to_position(range.start),
                    text.offset_to_position(range.end),
                ),
                expansion.text.clone(),
            ))),
            ..Default::default()
        };
        (shown, expansion)
    });
    shown.collect()
}

impl ForgeShell {
    /// After a character was typed. `local` says whether it would be enough
    /// for the suggestions that don't need a server.
    pub(in crate::shell) fn suggest_typed(
        &mut self,
        index: usize,
        typed: char,
        local: bool,
        cx: &mut Context<Self>,
    ) {
        let tab = &self.workspace.tabs[index];
        let triggers = self
            .language
            .running(tab)
            .and_then(|host| host.features.completion.as_deref());
        let Some(triggers) = triggers else {
            if local {
                self.suggest_locally(index, true, cx);
            }
            return;
        };
        let trigger = triggers.contains(&typed).then_some(typed);
        if trigger.is_some() || typed.is_alphabetic() || typed == '_' || local {
            self.suggest_from_server(index, trigger, true, cx);
        }
    }

    /// The user asked for suggestions.
    pub(in crate::shell) fn suggest(&mut self, index: usize, cx: &mut Context<Self>) {
        let tab = &self.workspace.tabs[index];
        let host = self.language.running(tab);
        if host.is_some_and(|host| host.features.completion.is_some()) {
            self.language.suggestions = Default::default();
            self.suggest_from_server(index, None, false, cx);
        } else {
            self.suggest_locally(index, false, cx);
        }
    }

    fn suggest_locally(&mut self, index: usize, automatic: bool, cx: &mut Context<Self>) {
        let tab = &mut self.workspace.tabs[index];
        let Some(state) = &tab.state else {
            return;
        };
        let lang = tab.language();
        let project = (!tab.scratch).then_some((&self.workspace.symbols, tab.path.as_path()));
        state.update(cx, |v, cx| {
            let registry = self.ui.extensions.registry();
            edit_actions::complete(v, lang, registry, project, &mut tab.snippets, automatic, cx);
        });
    }

    fn suggest_from_server(
        &mut self,
        index: usize,
        trigger: Option<char>,
        automatic: bool,
        cx: &mut Context<Self>,
    ) {
        let tab = &self.workspace.tabs[index];
        let Some(state) = &tab.state else {
            return;
        };
        let (id, revision, lang) = (tab.id, tab.revision, tab.language());
        let v = state.read(cx);
        let cursor = v.cursor();
        let start = cursor - snippets::prefix(v.text(), cursor, lang).len();
        let at = v.cursor_position();
        // A number isn't the start of anything.
        if automatic && v.text().char_at(start).is_some_and(char::is_numeric) && start < cursor {
            return;
        }
        let member = v.text().chars_at(start).reversed().next();
        let member = member.is_some_and(|c| matches!(c, '.' | ':'));
        let known = &self.language.suggestions;
        let same_word = known.tab == Some(id) && known.start == start && !known.items.is_empty();
        if same_word {
            self.show_suggestions(index, cx);
            if !self.language.suggestions.incomplete {
                return;
            }
        }
        let trigger = trigger.filter(|_| start == cursor);
        let Some(mut answer) =
            self.ask(id, |server, path| server.completion(path, at, trigger), cx)
        else {
            return;
        };
        self.language.suggestions.request = Some(cx.spawn(async move |this, cx| {
            let answer = if same_word || member || start == cursor {
                answer.await
            } else {
                let patience = cx.background_executor().timer(PATIENCE);
                let early = tokio::select! {
                    biased;
                    found = &mut answer => Some(found),
                    () = patience => None,
                };
                match early {
                    Some(found) => found,
                    None => {
                        let _ = this.update(cx, |s, cx| {
                            if let Some(index) = s.unchanged(id, revision, cursor, cx) {
                                s.suggest_locally(index, automatic, cx);
                            }
                        });
                        answer.await
                    }
                }
            };
            let _ = this.update(cx, |s, cx| {
                let Some(index) = s.unchanged(id, revision, cursor, cx) else {
                    return;
                };
                let Completions { items, incomplete } = answer.unwrap_or_default();
                let nothing = items.is_empty();
                let suggestions = &mut s.language.suggestions;
                suggestions.tab = Some(id);
                suggestions.start = start;
                suggestions.asked = cursor;
                suggestions.items = items;
                suggestions.incomplete = incomplete;
                // Comments and strings, for example.
                if nothing && !member && (start < cursor || !automatic) {
                    s.suggest_locally(index, automatic, cx);
                } else if !s.workspace.tabs[index].snippets.navigated() {
                    s.show_suggestions(index, cx);
                }
            });
        }));
    }

    /// The tab, if nothing has happened in it since.
    fn unchanged(&self, id: Uuid, revision: u64, cursor: usize, cx: &App) -> Option<usize> {
        let index = self.workspace.current_index();
        let tab = self.workspace.tabs.get(index)?;
        let same = tab.id == id && tab.revision == revision;
        (same && tab.state.as_ref()?.read(cx).cursor() == cursor).then_some(index)
    }

    fn show_suggestions(&mut self, index: usize, cx: &mut Context<Self>) {
        let tab = &mut self.workspace.tabs[index];
        let Some(state) = &tab.state else {
            return;
        };
        let lang = tab.language();
        let found = &self.language.suggestions;
        let registry = self.ui.extensions.registry();
        state.update(cx, |v, cx| {
            let cursor = v.cursor();
            let text = v.text().clone();
            let typed = text.slice(found.start..cursor).to_string();
            let shown = present(&text, found, cursor, &typed);
            let first = shown.first().map(|(_, expansion)| &expansion.text);
            // Nothing is left to complete, and Enter should start a new line.
            let done = shown.len() == 1 && first == Some(&typed);
            let (mut items, expansions): (Vec<_>, Vec<_>) = shown.into_iter().unzip();
            let member = text.chars_at(found.start).reversed().next();
            if !typed.is_empty() && !member.is_some_and(|c| matches!(c, '.' | ':')) {
                items.extend(tab.snippets.items(lang, &text, cursor, &typed));
                let snippets = registry.into_iter().flat_map(|r| r.snippets(lang));
                items.extend(edit_actions::snippet_items(&text, cursor, &typed, snippets));
            }
            tab.snippets.offer(expansions);
            if done && items.len() == 1 {
                items.clear();
            }
            v.present_completion_items(found.start, typed, items, cx);
        });
    }

    /// Add what an accepted suggestion needs, such as an import. The server
    /// gets the question before the new text, because it's about the old one.
    pub(in crate::shell) fn suggestion_accepted(
        &mut self,
        index: usize,
        accepted: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = std::mem::take(&mut self.language.suggestions);
        let tab = &self.workspace.tabs[index];
        let Some(mut item) = found.items.into_iter().nth(accepted) else {
            return;
        };
        let (Some(host), Some(state)) = (self.language.running(tab), &tab.state) else {
            return;
        };
        let ready = item.additional_text_edits.take().unwrap_or_default();
        // Only a server that wants to be asked again keeps data in an item.
        let lazy = ready.is_empty() && item.data.is_some();
        let answer = match &host.server {
            Some(server) if lazy => Some(server.resolve(tab.path.clone(), item)),
            _ => None,
        };
        if ready.is_empty() && answer.is_none() {
            return;
        }
        let state = state.downgrade();
        let above = state
            .read_with(cx, |v, _| Rope::from(v.text().slice(0..found.start)))
            .unwrap_or_default();
        self.language.import = Some(cx.spawn_in(window, async move |_, cx| {
            let edits = match answer {
                Some(answer) => answer.await.unwrap_or_default(),
                None => ready,
            };
            let _ = state.update_in(cx, |v, window, cx| {
                // Everything above the suggestion has to be as it was.
                let text = v.text();
                let same = text.len() >= above.len() && text.slice(0..above.len()) == above;
                let end = edits
                    .last()
                    .map(|edit| text.position_to_offset(&edit.range.end));
                if same && end.is_some_and(|end| end <= above.len()) {
                    refactor::apply_edits(v, &edits, window, cx);
                }
            });
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str) -> CompletionItem {
        CompletionItem {
            label: label.into(),
            ..Default::default()
        }
    }

    #[test]
    fn prefixes_come_first_then_word_starts_then_the_rest() {
        let labels = [
            "offset_map",
            "HashMap",
            "map",
            "Map",
            "m_a_p",
            "mop",
            "remap",
            "my_cap",
        ];
        let items: Vec<_> = labels.map(item).into();
        let found = |typed| -> Vec<_> { best(&items, typed).iter().map(|i| labels[*i]).collect() };
        let expected = ["Map", "map", "HashMap", "m_a_p", "offset_map", "my_cap"];
        assert_eq!(found("map"), ["map", "Map"]);
        assert_eq!(found("Map"), ["Map", "map"]);
        assert_eq!(found("mA"), expected);
        assert_eq!(found("hm"), ["HashMap"]);
        assert_eq!(found("").len(), labels.len());
        assert!(found("zz").is_empty());
    }

    #[test]
    fn the_matching_letters_are_highlighted() {
        for (typed, label, expected) in [
            ("hs", "HashSet", vec![0..1, 4..5]),
            ("el", "HTMLElement", vec![4..5, 5..6]),
            ("le", ".length", vec![1..2, 2..3]),
            ("trc", "traceCase", vec![0..1, 1..2, 5..6]),
            ("tre", "trace", vec![0..1, 1..2, 4..5]),
            ("né", "né", vec![0..1, 1..3]),
            ("ength", "length", vec![]),
        ] {
            assert_eq!(
                highlight(typed, &item(label)),
                expected,
                "{typed} in {label}"
            );
        }
    }

    #[test]
    fn the_servers_order_decides_between_equal_matches() {
        let mut items: Vec<_> = ["push", "push_str", "put"].map(item).into();
        items[0].sort_text = Some("b".into());
        items[1].sort_text = Some("a".into());
        items[2].preselect = Some(true);
        assert_eq!(best(&items, "pu"), [2, 1, 0]);
    }

    fn found(items: Vec<CompletionItem>, start: usize, asked: usize) -> Suggestions {
        Suggestions {
            start,
            asked,
            items,
            ..Default::default()
        }
    }

    #[test]
    fn edits_cover_the_word_as_it_is_now() {
        // Asked after "🦀.l", and "en" followed.
        let text = Rope::from("    🦀.len x");
        let start = "    🦀.".len();
        let at = |column| lsp_types::Position::new(0, column);
        let mut method = item("len()");
        method.filter_text = Some("len".into());
        method.insert_text_format = Some(InsertTextFormat::SNIPPET);
        let edit = TextEdit::new(
            lsp_types::Range::new(at(6), at(7)),
            "len(${1:a}) {\n}$0".into(),
        );
        method.text_edit = Some(CompletionTextEdit::Edit(edit));
        let shown = present(
            &text,
            &found(vec![method], start, start + 1),
            start + 3,
            "len",
        );
        let (item, expansion) = &shown[0];
        let Some(CompletionTextEdit::Edit(edit)) = &item.text_edit else {
            panic!("Missing edit");
        };
        assert_eq!(edit.range, lsp_types::Range::new(at(6), at(9)));
        assert_eq!(edit.new_text, "len(a) {\n    }");
        assert_eq!(expansion.fields.first(), Some(&(start + 4..start + 5)));
        assert_eq!(expansion.finish, start + edit.new_text.len());
    }

    #[test]
    fn one_name_from_two_modules_can_be_told_apart() {
        let text = Rope::from("x = é Map");
        let start = "x = é ".len();
        let items = vec![item("Map"), item("Map"), item("Map")];
        let shown = present(&text, &found(items, start, start + 3), start + 3, "Map");
        let edits: Vec<_> = shown
            .iter()
            .map(|(_, e)| (e.source, e.start, e.text.as_str()))
            .collect();
        let expected = [
            (Some(0), start, "Map"),
            (Some(1), start - 1, " Map"),
            (Some(2), start - 3, "é Map"),
        ];
        assert_eq!(edits, expected);
    }
}
