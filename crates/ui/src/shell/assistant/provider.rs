//! Per-window model configuration and the lifetime of explicit requests.
//! Credentials live only on the selected provider and its in-flight task.
use super::*;
use forge_assistant::{Configured, Provider};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Source {
    #[default]
    Offline,
    Ollama,
    Manual,
    Launch,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Offline => "Offline",
            Self::Ollama => "Ollama",
            Self::Launch => "Compatible API",
            Self::Manual => "Configured API",
        }
    }

    fn load(self) -> Result<Option<Configured>, String> {
        match self {
            Self::Offline | Self::Manual => Ok(None),
            Self::Ollama => Ok(Some(Configured { provider: Provider::ollama(), model: None })),
            Self::Launch => Configured::from_env()
                .map_err(|error| error.to_string())?
                .map(Some)
                .ok_or_else(|| "Set FORGE_AI_BASE_URL before launching Wrenna, then choose Compatible API again.".to_string()),
        }
    }
}

struct Job {
    id: Uuid,
    handle: tokio::task::AbortHandle,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

#[derive(Default)]
pub(in crate::shell) struct Models {
    pub(super) source: Source,
    pub(super) connection: Option<Configured>,
    /// Identity is renewed even if a newly activated URL matches an earlier
    /// one. The new connection could be using another credential.
    pub(super) instance: Uuid,
    pub(super) ids: Vec<String>,
    pub(in crate::shell) issue: Option<String>,
    pub(super) status: Option<String>,
    pub(in crate::shell) pending: Option<sharing::Share>,
    pub(super) agent: Option<agent::Agent>,
    discovery: Option<Job>,
    chat: Option<Job>,
}

impl Models {
    pub(super) fn provider(&self) -> Option<&Provider> {
        self.connection.as_ref().map(|c| &c.provider)
    }

    pub(super) fn model(&self) -> Option<&str> {
        self.connection.as_ref()?.model.as_deref()
    }

    pub(super) fn discovering(&self) -> bool {
        self.discovery.is_some()
    }

    pub(super) fn running(&self) -> bool {
        self.chat.is_some() || self.agent.is_some()
    }

    pub(in crate::shell) fn label(&self) -> &str {
        self.model().unwrap_or_else(|| self.source.label())
    }

    pub(in crate::shell) fn summary(&self) -> &'static str {
        if self.agent.as_ref().is_some_and(|agent| agent.reviewing) {
            "Awaiting your review"
        } else if self.agent.is_some() {
            "Agent working"
        } else if self.running() {
            "Waiting for response"
        } else if self.discovering() {
            "Refreshing models…"
        } else if self.source == Source::Offline {
            "Offline · Local tools"
        } else if self.provider().is_none() {
            "Check configuration"
        } else if self.model().is_none() {
            "Choose a model"
        } else if self.provider().is_some_and(Provider::is_local) {
            "Local endpoint"
        } else {
            "Remote endpoint"
        }
    }

    pub(super) fn destination(&self) -> String {
        match self.provider() {
            Some(p) => format!(
                "{}  ·  {}  ·  {}",
                p.destination(),
                if p.is_local() { "Loopback" } else { "Remote" },
                if p.has_key() {
                    "API key set"
                } else {
                    "No API key"
                }
            ),
            None => self.summary().to_string(),
        }
    }

    fn activate(&mut self, source: Source) {
        *self = Self {
            source,
            instance: Uuid::new_v4(),
            ..Default::default()
        };
        match source.load() {
            Ok(connection) => self.connection = connection,
            Err(issue) => self.issue = Some(issue),
        }
    }

    fn accept_models(&mut self, id: Uuid, result: Result<Vec<String>, String>) -> bool {
        if self.discovery.as_ref().is_none_or(|job| job.id != id) {
            return false;
        }
        self.discovery = None;
        match result {
            Ok(ids) => {
                self.status = Some(format!("Received {} model IDs", ids.len()));
                self.ids = ids;
            }
            Err(error) => self.issue = Some(error),
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Streaming,
    Complete,
    Interrupted,
    Failed,
}

#[derive(Clone)]
pub(super) struct Exchange {
    pub instance: Uuid,
    pub model: String,
    pub state: State,
    pub edit: bool,
}

impl Answer {
    pub(super) fn interrupted(&self) -> bool {
        self.exchange
            .as_ref()
            .is_some_and(|info| matches!(info.state, State::Interrupted | State::Failed))
    }

    pub(super) fn finish_exchange(&mut self, state: State, message: &str) {
        if let Some(exchange) = &mut self.exchange {
            exchange.state = state;
            self.activity = format!("{}  ·  {message}", exchange.model);
        }
    }
}

impl Session {
    pub(super) fn activate_provider(&mut self, source: Source) {
        self.stop_chat();
        self.models.activate(source);
    }

    pub(super) fn select_model(&mut self, id: String) {
        if forge_assistant::valid_model(&id) && self.models.connection.is_some() {
            self.stop_chat();
            if let Some(c) = &mut self.models.connection {
                c.model = Some(id);
            }
            self.models.issue = None;
        }
    }

    pub(in crate::shell) fn stop_chat(&mut self) {
        self.models.pending = None;
        if self.models.agent.take().is_some() || self.models.chat.take().is_some() {
            let chat = self.chats.active_mut();
            if let Some((_, answer)) = chat.turns.last_mut() {
                answer.finish_exchange(State::Interrupted, "Stopped");
                answer.failure =
                    Some("Request stopped. Any partial answer is excluded from history.".into());
            }
            chat.updated = chrono::Local::now();
        }
    }
}

impl ForgeShell {
    pub(super) fn refresh_models(&mut self, cx: &mut Context<Self>) {
        let models = &mut self.ui.models;
        if models.discovery.take().is_some() {
            models.status = Some("Refresh cancelled".into());
            return;
        }
        let Some(provider) = models.provider().cloned() else {
            return;
        };
        models.issue = None;
        models.status = None;
        let id = Uuid::new_v4();
        let task = self.runtime.spawn(async move { provider.models().await });
        models.discovery = Some(Job {
            id,
            handle: task.abort_handle(),
        });
        cx.spawn(async move |shell, cx| {
            let result = task
                .await
                .map_err(|_| "Could not load models. Retry the refresh.".to_owned())
                .and_then(|r| r.map_err(|error| error.to_string()));
            let _ = shell.update(cx, |s, cx| {
                if s.ui.models.accept_models(id, result) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn start_chat(&mut self, share: sharing::Share, cx: &mut Context<Self>) {
        if self.ui.chats.active().agent && !share.request.suggest_edit {
            self.start_agent(share, cx);
            return;
        }
        let Some(provider) = self.ui.models.provider().cloned() else {
            return;
        };
        let id = Uuid::new_v4();
        let request = share.request;
        let exchange = Exchange {
            instance: share.instance,
            model: request.model.clone(),
            state: State::Streaming,
            edit: request.suggest_edit,
        };
        let action = if request.suggest_edit {
            "Preparing edit…"
        } else {
            "Responding…"
        };
        let detail = format!(
            "{}  ·  {}  ·  {} file(s)  ·  {} prior exchange(s)",
            provider.base_url(),
            role_name(request.role),
            request.documents.len(),
            request.history.len()
        );
        self.ui.send(Answer {
            activity: format!("{}  ·  {action}", request.model),
            detail,
            exchange: Some(exchange),
            ..Default::default()
        });
        // Buffer one bounded answer on the worker. A burst of deltas creates
        // neither an unbounded queue nor a repaint for each token.
        let accumulated = Arc::new(Mutex::new(String::new()));
        let writer = Arc::clone(&accumulated);
        let task = self.runtime.spawn(async move {
            provider
                .complete(&request, |delta| writer.lock().push_str(delta))
                .await
        });
        self.ui.models.chat = Some(Job {
            id,
            handle: task.abort_handle(),
        });
        cx.spawn(async move |shell, cx| {
            while !task.is_finished() {
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
                if task.is_finished() {
                    break;
                }
                let chunk = std::mem::take(&mut *accumulated.lock());
                if chunk.is_empty() {
                    continue;
                }
                if !shell
                    .update(cx, |s, cx| {
                        if !s.current_request(id, &share.root, share.chat) {
                            return false;
                        }
                        let chat = s.ui.chats.active_mut();
                        if let Some((_, answer)) = chat.turns.last_mut() {
                            answer.text.push_str(&chunk);
                            answer.follow_response();
                        }
                        chat.follow_if_at_bottom();
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    task.abort();
                    return;
                }
            }
            let result = task
                .await
                .map_err(|_| {
                    "The request ended unexpectedly. Review your prompt and retry.".to_string()
                })
                .and_then(|r| r.map_err(|error| error.to_string()));
            let _ = shell.update(cx, |s, cx| {
                if !s.current_request(id, &share.root, share.chat) {
                    return;
                }
                s.ui.models.chat = None;
                let chat = s.ui.chats.active_mut();
                let Some((_, answer)) = chat.turns.last_mut() else {
                    return;
                };
                match result {
                    Ok(complete) => {
                        answer.text = complete.text;
                        answer.finish_exchange(State::Complete, role_name(chat.role));
                        if let (Some(edit), Some(original)) = (complete.edit, share.target) {
                            answer.proposal = Some(Box::new(review::Proposal::suggested(
                                original,
                                edit.replacement,
                            )));
                        }
                    }
                    Err(error) => {
                        answer.finish_exchange(State::Failed, "Failed");
                        answer.failure = Some(error);
                    }
                }
                answer.follow_response();
                chat.updated = chrono::Local::now();
                chat.follow_if_at_bottom();
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn current_request(&self, id: Uuid, root: &Option<PathBuf>, chat: usize) -> bool {
        self.ui.models.chat.as_ref().is_some_and(|job| job.id == id)
            && self.workspace.root == *root
            && self.ui.chats.current == chat
    }
}

impl Chat {
    fn follow_if_at_bottom(&self) {
        if self.scroll.max_offset().y + self.scroll.offset().y < px(32.) {
            self.scroll.scroll_to_bottom();
        }
    }
}
