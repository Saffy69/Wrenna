//! What the editor component asks the server for by itself. It calls these
//! while the editor, and often the whole window, is borrowed. Everything that
//! needs the shell therefore happens in a task.
use super::*;
use anyhow::Result;
use gpui::{Entity, SharedString, Task, WeakEntity};
use gpui_component::input::{
    CodeActionProvider, DefinitionProvider, HoverProvider, InlayHintProvider, Rope,
};
use lsp_types::{CodeAction, Hover, InlayHint, LocationLink};
use std::{ops::Range, rc::Rc};

#[derive(Clone)]
struct Provider {
    shell: WeakEntity<ForgeShell>,
    tab: Uuid,
}

pub(super) fn install(
    v: &mut EditorState,
    shell: WeakEntity<ForgeShell>,
    tab: Uuid,
    features: &Features,
) {
    let provider = Rc::new(Provider { shell, tab });
    let lsp = v.lsp_mut();
    // Enough for most signatures.
    lsp.completion_menu.max_width = gpui::px(460.);
    lsp.set_completion_highlighter(Rc::new(super::suggest::highlight));
    lsp.hover_provider = features.hover.then(|| provider.clone() as _);
    lsp.definition_provider = features.definition.then(|| provider.clone() as _);
    lsp.code_action_providers = vec![];
    if features.actions {
        lsp.code_action_providers.push(provider.clone());
    }
    // It has to stay, or the last hints would too.
    if features.hints || lsp.inlay_hint_provider.is_some() {
        lsp.inlay_hint_provider = Some(provider.clone());
    }
    let shell = provider.shell.clone();
    lsp.show_document = Some(Rc::new(move |target, _, cx| {
        let (shell, target) = (shell.clone(), target.clone());
        let position = target.selection.map(|range| range.start);
        cx.spawn(async move |cx| {
            shell.update(cx, |s, cx| s.show_location(&target.uri, position, cx))
        })
        .detach();
        true
    }));
}

impl Provider {
    /// `None` without a server that could answer.
    fn ask<T: 'static>(
        &self,
        question: impl FnOnce(&Server, PathBuf) -> Answer<T> + 'static,
        cx: &mut App,
    ) -> Task<Result<Option<T>>> {
        let Self { shell, tab } = self.clone();
        cx.spawn(async move |cx| {
            let answer = shell.update(cx, |s, cx| s.ask(tab, question, cx))?;
            Ok(match answer {
                Some(answer) => Some(answer.await?),
                None => None,
            })
        })
    }
}

impl HoverProvider for Provider {
    fn hover(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let at = text.offset_to_position(offset);
        let answer = self.ask(move |server, path| server.hover(path, at), cx);
        cx.spawn(async move |_| Ok(answer.await?.flatten()))
    }
}

impl DefinitionProvider for Provider {
    fn definitions(
        &self,
        text: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let at = text.offset_to_position(offset);
        let answer = self.ask(move |server, path| server.definition(path, at), cx);
        cx.spawn(async move |_| Ok(answer.await?.unwrap_or_default()))
    }
}

impl InlayHintProvider for Provider {
    fn inlay_hints(
        &self,
        _: &Rope,
        _: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<InlayHint>>> {
        let Self { shell, tab } = self.clone();
        cx.spawn(async move |cx| {
            let answer = shell.update(cx, |s, cx| {
                let shown = s.core.lock().config().inlay_hints;
                let ask = |server: &Server, path| server.hints(path);
                shown.then(|| s.ask(tab, ask, cx)).flatten()
            })?;
            // An error keeps the hints that are there, and nothing clears them.
            Ok(match answer {
                Some(answer) => answer.await?,
                None => vec![],
            })
        })
    }
}

impl CodeActionProvider for Provider {
    fn id(&self) -> SharedString {
        "language-server".into()
    }

    fn code_actions(
        &self,
        state: Entity<EditorState>,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<CodeAction>>> {
        let text = state.read(cx).text();
        let range = lsp_types::Range::new(
            text.offset_to_position(range.start),
            text.offset_to_position(range.end),
        );
        let answer = self.ask(move |server, path| server.actions(path, range), cx);
        cx.spawn(async move |_| Ok(answer.await?.unwrap_or_default()))
    }

    fn perform_code_action(
        &self,
        _: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<()>> {
        let Self { shell, tab } = self.clone();
        cx.spawn(async move |cx| {
            shell.update(cx, |s, cx| {
                let title = action.title.clone();
                s.request_edits(tab, title, |server, _| server.perform(action), cx);
            })
        })
    }
}
