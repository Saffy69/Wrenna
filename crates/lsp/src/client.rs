//! JSON-RPC over one pair of streams. Replies can arrive in any order.
use crate::{Error, Result, wire};
use lsp_types::{
    Command, ExecuteCommandParams, WorkspaceEdit,
    notification::{DidChangeTextDocument, Notification},
    request::{ExecuteCommand, Request},
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io,
    sync::{
        Arc,
        atomic::{AtomicI64, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, BufReader},
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{sleep, timeout},
};

/// A server that stops reading for this long is hung, not busy.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);

/// Servers drop questions when they learn something new about the project,
/// which happens all the time while one loads.
const CONTENT_MODIFIED: i64 = -32801;
const RETRIES: usize = 20;
const RETRY_DELAY: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
enum Id {
    Number(i64),
    Text(String),
}

#[derive(Deserialize)]
struct Message {
    id: Option<Id>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    result: Value,
    error: Option<Failure>,
}

#[derive(Debug, Deserialize)]
struct Failure {
    #[serde(default)]
    code: i64,
    message: String,
}

#[derive(Debug)]
pub(crate) struct Incoming {
    pub method: String,
    pub params: Value,
}

type Reply = std::result::Result<Value, Failure>;

/// `None` once the streams close, so a late request fails at once.
type Pending = Arc<Mutex<Option<HashMap<i64, oneshot::Sender<Reply>>>>>;

enum Outgoing {
    Message(Vec<u8>),
    /// Answered once everything before it has been written.
    Flush(oneshot::Sender<()>),
}

#[derive(Clone)]
pub(crate) struct Client {
    out: mpsc::UnboundedSender<Outgoing>,
    pending: Pending,
    next: Arc<AtomicI64>,
    /// How many edits the server has been told about.
    changes: Arc<AtomicU64>,
    settings: Arc<Value>,
    /// Edits from the command that is running, if there is one.
    edits: Arc<Mutex<Option<Vec<WorkspaceEdit>>>>,
}

/// Dropping a request that is still waiting tells the server to stop.
struct Waiting<'a> {
    client: &'a Client,
    id: i64,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let waiting = self
            .client
            .pending
            .lock()
            .as_mut()
            .is_some_and(|pending| pending.remove(&self.id).is_some());
        if waiting {
            self.client.send(&json!({
                "jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": self.id}
            }));
        }
    }
}

impl Client {
    /// The streams stay open for as long as the returned tasks. The receiver
    /// yields notifications and ends when the connection does.
    pub fn new(
        reader: impl AsyncRead + Send + Unpin + 'static,
        mut writer: impl AsyncWrite + Send + Unpin + 'static,
        settings: Value,
    ) -> (Self, mpsc::UnboundedReceiver<Incoming>, JoinSet<()>) {
        let (out, mut queue) = mpsc::unbounded_channel();
        let (notify, incoming) = mpsc::unbounded_channel();
        let client = Self {
            out,
            pending: Arc::new(Mutex::new(Some(HashMap::new()))),
            next: Default::default(),
            changes: Default::default(),
            settings: Arc::new(settings),
            edits: Default::default(),
        };
        let mut tasks = JoinSet::new();
        let receiving = client.clone();
        tasks.spawn(async move {
            let mut reader = BufReader::new(reader);
            let error = loop {
                match wire::read(&mut reader).await {
                    Ok(Some(body)) => {
                        if let Err(error) = receiving.receive(&body, &notify) {
                            break Some(error);
                        }
                    }
                    Ok(None) => break None,
                    Err(error) => break Some(error),
                }
            };
            if let Some(error) = error {
                tracing::warn!(%error, "Language server connection failed");
            }
            receiving.close();
        });
        let sending = client.clone();
        tasks.spawn(async move {
            while let Some(next) = queue.recv().await {
                let body = match next {
                    Outgoing::Message(body) => body,
                    Outgoing::Flush(done) => {
                        let _ = done.send(());
                        continue;
                    }
                };
                if !matches!(
                    timeout(WRITE_TIMEOUT, wire::write(&mut writer, &body)).await,
                    Ok(Ok(()))
                ) {
                    break;
                }
            }
            sending.close();
        });
        (client, incoming, tasks)
    }

    fn close(&self) {
        // Dropping the reply channels wakes every waiting request.
        self.pending.lock().take();
    }

    pub fn is_closed(&self) -> bool {
        self.pending.lock().is_none()
    }

    fn send(&self, message: &Value) {
        // A closed connection is reported by its receiver, not each write.
        let _ = self
            .out
            .send(Outgoing::Message(message.to_string().into_bytes()));
    }

    /// Dropping the connection's tasks discards messages still in the queue.
    pub async fn flush(&self) {
        let (done, written) = oneshot::channel();
        if self.out.send(Outgoing::Flush(done)).is_ok() {
            let _ = written.await;
        }
    }

    fn receive(&self, body: &[u8], notify: &mpsc::UnboundedSender<Incoming>) -> io::Result<()> {
        let message: Message = serde_json::from_slice(body)?;
        match (message.method, message.id) {
            (Some(method), Some(id)) => {
                let params = message.params;
                match method.as_str() {
                    // Nothing has to be looked up before these are answered.
                    "workspace/diagnostic/refresh"
                    | "workspace/inlayHint/refresh"
                    | "workspace/semanticTokens/refresh" => {
                        self.reply(&id, Value::Null);
                        let _ = notify.send(Incoming { method, params });
                    }
                    _ => self.answer(&method, params, &id),
                }
            }
            (Some(method), None) => {
                let params = message.params;
                let _ = notify.send(Incoming { method, params });
            }
            (None, Some(Id::Number(id))) => {
                let reply = self.pending.lock().as_mut().and_then(|p| p.remove(&id));
                // A cancelled request can still get a reply.
                if let Some(reply) = reply {
                    let _ = reply.send(match message.error {
                        Some(error) => Err(error),
                        None => Ok(message.result),
                    });
                }
            }
            _ => tracing::debug!("Ignored a language server reply without a known ID"),
        }
        Ok(())
    }

    /// Servers block on some of these, so each one gets an answer.
    fn answer(&self, method: &str, mut params: Value, id: &Id) {
        let result = match method {
            // Null means "use the default" for a requested section.
            "workspace/configuration" => {
                let setting = |item: &Value| {
                    let path = item["section"].as_str()?.replace('.', "/");
                    self.settings.pointer(&format!("/{path}")).cloned()
                };
                let items = params["items"].as_array();
                let found = items.into_iter().flatten().map(setting);
                found.map(Option::unwrap_or_default).collect()
            }
            // Only as part of something that the user asked for.
            "workspace/applyEdit" => {
                let edit = serde_json::from_value(params["edit"].take());
                let mut edits = self.edits.lock();
                let applied = match (edits.as_mut(), edit) {
                    (Some(edits), Ok(edit)) => {
                        edits.push(edit);
                        true
                    }
                    _ => false,
                };
                json!({"applied": applied})
            }
            "client/registerCapability"
            | "client/unregisterCapability"
            | "window/workDoneProgress/create"
            | "window/showMessageRequest" => Value::Null,
            _ => {
                self.send(&json!({"jsonrpc": "2.0", "id": id, "error": {
                    "code": -32601, "message": "Method not supported"
                }}));
                return;
            }
        };
        self.reply(id, result);
    }

    fn reply(&self, id: &Id, result: Value) {
        self.send(&json!({"jsonrpc": "2.0", "id": id, "result": result}));
    }

    /// Runs a command and collects the edits that it sends back.
    pub async fn execute(&self, command: Command) -> (Result<()>, Vec<WorkspaceEdit>) {
        *self.edits.lock() = Some(vec![]);
        let params = ExecuteCommandParams {
            command: command.command,
            arguments: command.arguments.unwrap_or_default(),
            work_done_progress_params: Default::default(),
        };
        let result = self.request::<ExecuteCommand>(params).await;
        let edits = self.edits.lock().take();
        (result.map(|_| ()), edits.unwrap_or_default())
    }

    pub fn notify<N: Notification>(&self, params: N::Params) {
        if N::METHOD == DidChangeTextDocument::METHOD {
            self.changes.fetch_add(1, Ordering::Relaxed);
        }
        self.send(&json!({"jsonrpc": "2.0", "method": N::METHOD, "params": params}));
    }

    pub async fn request<R: Request>(&self, params: R::Params) -> Result<R::Result> {
        let mut params = serde_json::to_value(params).map_err(|_| Error::Protocol)?;
        if let Value::Object(fields) = &mut params {
            // TypeScript's server rejects null where a field is optional.
            fields.retain(|_, value| !value.is_null());
        }
        let changes = self.changes.load(Ordering::Relaxed);
        let mut retries = 0;
        loop {
            match self.ask(R::METHOD, &params).await? {
                Ok(result) => return serde_json::from_value(result).map_err(|_| Error::Protocol),
                // After an edit the question could be about another place.
                Err(failure)
                    if failure.code == CONTENT_MODIFIED
                        && retries < RETRIES
                        && changes == self.changes.load(Ordering::Relaxed) =>
                {
                    retries += 1;
                    sleep(RETRY_DELAY).await;
                }
                Err(failure) => return Err(Error::Server(failure.message)),
            }
        }
    }

    async fn ask(&self, method: &str, params: &Value) -> Result<Reply> {
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (tx, rx) = oneshot::channel();
        self.pending
            .lock()
            .as_mut()
            .ok_or(Error::Closed)?
            .insert(id, tx);
        let _waiting = Waiting { client: self, id };
        let mut message = json!({"jsonrpc": "2.0", "id": id, "method": method});
        // Methods without parameters, such as shutdown, must omit them.
        if !params.is_null() {
            message["params"] = params.clone();
        }
        self.send(&message);
        rx.await.map_err(|_| Error::Closed)
    }
}
