mod administration;
mod commands;
mod lifecycle;
mod menu;
mod parts;
mod scheduler;
mod selection;
mod stored_lenses;
mod symbol_hover;
mod translation;
mod worker;

use tokio::{runtime, sync::mpsc as queue};
type JobSender<C> = queue::Sender<Job<C>>;
type JobReceiver<C> = queue::Receiver<Job<C>>;
use commands::ServerCommand;
use menu::Card;
use scheduler::{PendingReply, Scheduler, Sharing, Translation, TranslationRequest};
use selection::Selection;
use stored_lenses::Lookups;
use symbol_hover::{Failures, PREPARE_HOVER, TRANSLATE_HOVER};
#[cfg(test)]
use worker::run_job;
use worker::{Administered, Completion, Finished, Job, Task, WorkerEvent, worker};

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use crossbeam_channel::{RecvTimeoutError, Sender, after, bounded, never, select};
use futures_util::{StreamExt, stream};
#[cfg(test)]
use lsp_server::Connection;
use lsp_server::{ErrorCode, Message, Request, RequestId, Response, ResponseError};
#[cfg(test)]
use lsp_types::CodeLens;
use lsp_types::{
    CancelParams, CodeAction, CodeActionKind, CodeActionOptions, CodeActionParams,
    CodeActionProviderCapability, CodeLensOptions, CodeLensParams, Command,
    DidChangeTextDocumentParams, DidCloseTextDocumentParams, DidOpenTextDocumentParams,
    ExecuteCommandOptions, ExecuteCommandParams, Hover, HoverContents, HoverParams,
    HoverProviderCapability, InitializeParams, InitializeResult, MarkupContent, MarkupKind,
    MessageType, NumberOrString, Position, PositionEncodingKind, Range, ServerCapabilities,
    ServerInfo, TextDocumentSyncCapability, TextDocumentSyncKind, TextDocumentSyncOptions, Uri,
    WorkDoneProgressCancelParams,
    notification::{
        DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Exit, Initialized,
        Notification,
    },
    request::{
        CodeActionRequest, CodeLensRequest, ExecuteCommand, HoverRequest, Initialize,
        Request as LspRequest, Shutdown,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::sync::watch;

#[cfg(test)]
use crate::providers::mock::MockContext;
use crate::{
    config::{
        AnthropicModel, CompatibleModel, ProviderSettings, Settings, features::Feature, language,
    },
    language::Language,
    providers::{
        AccountChange, AuthUiState, ChoiceKind, Interaction, Output, OutputOptions, Translated,
        TranslationProvider,
        anthropic::AnthropicProvider,
        chatgpt::ChatGptProvider,
        credential_directory,
        deepl::DeepLProvider,
        error::{Error as ProviderError, ErrorKind, credentials::CredentialError},
        google::GoogleProvider,
        mock::{MockOptions, MockProvider},
        openai_api::OpenAiApiProvider,
        openai_compatible::CompatibleProvider,
        plamo_translate::PlamoProvider,
        unset::UnsetProvider,
    },
    store::{Store, disk},
    text::comments::Failure,
};

use super::{
    activity::{Activity, Phase, Problem, Work},
    document::Document,
    preview::{
        Preview,
        cache::{Cache, Lens, Stored, overlaps},
        files::PreviewFiles,
        header, label_shown, plain_text, shown,
    },
    transport::{Transport, start_stdio},
    ui::{Answers, Purpose, Ui, UiCapabilities},
};

type ServerResult<T> = Result<T, Box<dyn Error + Send + Sync>>;
type RequestResult<T> = Result<T, ResponseError>;

const COMMAND: &str = "translation-lsp.translate-selection";
const RETRY_COMMAND: &str = "translation-lsp.retry";
/// [`COMMAND`] run from a CodeLens, whose range shows the translation.
const LENS_TRANSLATE_COMMAND: &str = "translation-lsp.translate-lens";
/// [`RETRY_COMMAND`] run from a CodeLens, whose range shows the translation.
const LENS_RETRY_COMMAND: &str = "translation-lsp.retry-lens";
/// The command of a CodeLens that only shows a text.
const LENS_COMMAND: &str = "translation-lsp.lens";
/// The command of a CodeLens that shows the whole translation or failure of
/// its range in an editor message.
const SHOW_COMMAND: &str = "translation-lsp.show-translation";
const DOCUMENT_COMMAND: &str = "translation-lsp.open-translation";
/// [`DOCUMENT_COMMAND`] run from the CodeLens of the menu, which translates
/// the whole document as it is now.
const LENS_DOCUMENT_COMMAND: &str = "translation-lsp.open-translation-lens";
const SETTINGS_COMMAND: &str = "translation-lsp.settings";
/// The command of the CodeLens that opens the server menu.
const MENU_COMMAND: &str = "translation-lsp.menu";
/// Turns the automatic features off until the server stops.
const AUTOMATIC_OFF_COMMAND: &str = "translation-lsp.turn-off-automatic-translation";
/// Turns the automatic features back to what the settings say.
const AUTOMATIC_ON_COMMAND: &str = "translation-lsp.turn-on-automatic-translation";
/// Opens the settings of the editor: Zed's settings file, or those of an
/// editor that names `openSettings`. The ID stays as it was, since Zed keeps
/// CodeLenses that send it.
const OPEN_SETTINGS_COMMAND: &str = "translation-lsp.open-zed-settings";
const ACTION_KIND: &str = "translation";
const TRANSLATION_READY: &str = "Translation ready. Hover over the selected text to view it.";
const WORKER_EVENT_CHANNEL_CAPACITY: usize = 8;
const CANCEL_COMMAND: &str = "translation-lsp.cancel-range";
const CANCEL_ALL_COMMAND: &str = "translation-lsp.cancel-all";
const DELETE_COMMAND: &str = "translation-lsp.delete-translation";
const DELETE_DOCUMENT_COMMAND: &str = "translation-lsp.delete-document-translations";
const DELETE_ALL_COMMAND: &str = "translation-lsp.delete-all-translations";

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TranslationTarget {
    uri: Uri,
    version: i32,
    session: u64,
    range: Range,
    target_language: String,
}

/// A CodeLens with a command that is ready to run.
#[derive(Serialize)]
pub(super) struct LensItem {
    range: Range,
    command: LensCommand,
}

/// The command and its optional single argument sent with a CodeLens.
#[derive(Clone, Serialize)]
struct LensCommand {
    title: String,
    command: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    arguments: Option<[LensArgument; 1]>,
}

/// The argument of a CodeLens command, serialized as the argument's own value.
#[derive(Clone, Serialize)]
#[serde(untagged)]
enum LensArgument {
    Target(TranslationTarget),
    Ticket(u64),
    Document(Uri),
}

struct Administration<C> {
    /// The request that the operation answers when it ends. An operation
    /// chosen on a menu card answers none.
    request: Option<RequestId>,
    change: AccountChange,
    stop: watch::Sender<Option<Instant>>,
    deadline: Instant,
    /// The context when a command that asks before it changes the account was
    /// taken, to tell afterwards whether it did.
    context: Option<C>,
}

/// The problem shown in the status, with the translation it came from, so that
/// it is cleared when that translation's document or account changes.
struct ShownProblem<C> {
    problem: Problem,
    target: TranslationTarget,
    context: Option<C>,
}

struct Server<P: TranslationProvider> {
    provider: P,
    settings: Settings,
    ui: Ui,
    activity: Activity,
    preview_files: PreviewFiles,
    cache: Cache<P::Context>,
    /// The translations kept by what was sent, which outlive the cache.
    store: Store,
    /// The translations of what other extensions show in Hover, kept as in
    /// `store`.
    descriptions: Store,
    /// The translations of what other extensions show in Hover that failed.
    failures: Failures<P::Context>,
    /// The lookups of stored translations for the CodeLenses of comments.
    lookups: Lookups<P::Context>,
    problem: Option<ShownProblem<P::Context>>,
    /// The account operations by their tickets.
    administrations: HashMap<u64, Administration<P::Context>>,
    documents: HashMap<Uri, Document>,
    scheduler: Scheduler<P::Context>,
    selection: Option<Selection<P::Context>>,
    previous_selection: Option<TranslationTarget>,
    adjusting_ticket: Option<u64>,
    next_session: u64,
    next_ticket: u64,
    jobs: Option<JobSender<P::Context>>,
    worker: Option<thread::JoinHandle<()>>,
    admin_jobs: Option<JobSender<P::Context>>,
    /// The range translations in progress when the editor was last asked to
    /// request CodeLenses again.
    lens_tickets: Vec<u64>,
    /// The open cards, by the requests whose responses tell which button
    /// the user pressed, with how they tell it.
    cards: HashMap<RequestId, (Card, Answers)>,
}

pub fn run_stdio() -> ServerResult<()> {
    let options = MockOptions::from_args()?;
    let (connection, io_threads) = start_stdio();
    let result = serve(
        &connection,
        options,
        credential_directory::locate(),
        disk::locate(),
    );
    drop(connection);
    // Flush initialize errors too; the reader stops at the client's exit or EOF.
    let io_result = io_threads.join();
    result?;
    io_result?;
    Ok(())
}

/// `key_directory` is where the providers that take API keys look for their key
/// files, and `cache_directory` is where `disk_cache` keeps translations. Tests
/// pass directories of their own, so that none reads the key or the
/// translations of the user.
fn serve(
    connection: &Transport,
    options: MockOptions,
    key_directory: Result<PathBuf, CredentialError>,
    cache_directory: Option<PathBuf>,
) -> ServerResult<()> {
    let (id, params) = wait_for_initialize(connection)?;
    let params: InitializeParams = serde_json::from_value(params)?;
    let settings =
        Settings::from_options(params.initialization_options).inspect_err(|message| {
            let _ = respond(
                connection,
                id.clone(),
                Err(failure(ErrorCode::InvalidParams, &message.to_string())),
            );
        })?;
    let ui = Ui::new(
        connection.outbox(),
        UiCapabilities::from(&params.capabilities),
    );
    let initialized = match settings.provider {
        ProviderSettings::Unset => capabilities::<UnsetProvider>(),
        ProviderSettings::Mock {} => capabilities::<MockProvider>(),
        ProviderSettings::Chatgpt(_) => capabilities::<ChatGptProvider>(),
        ProviderSettings::Anthropic { .. } => capabilities::<AnthropicProvider>(),
        ProviderSettings::OpenAiApi(_) => capabilities::<OpenAiApiProvider>(),
        ProviderSettings::OpenAiCompatible { .. } => capabilities::<CompatibleProvider>(),
        ProviderSettings::DeepL {} => capabilities::<DeepLProvider>(),
        ProviderSettings::GoogleTranslate {} => capabilities::<GoogleProvider>(),
        ProviderSettings::PlamoTranslate { .. } => capabilities::<PlamoProvider>(),
    };
    finish_initialize(connection, id, initialized)?;

    match settings.provider.clone() {
        ProviderSettings::Unset => {
            let provider = UnsetProvider::new(ui.capabilities.open_settings);
            prompt_setup(ui.clone(), provider.clone())?;
            serve_initialized(connection, settings, ui, provider, cache_directory)
        }
        ProviderSettings::Mock {} => {
            let mut settings = settings;
            options.apply_timeouts(&mut settings);
            serve_initialized(
                connection,
                settings,
                ui,
                MockProvider::new(options),
                cache_directory,
            )
        }
        ProviderSettings::Chatgpt(options) => {
            let provider = ChatGptProvider::new(
                options.into(),
                settings.source_language.clone(),
                settings.translation_limits.output_kib,
            )?;
            serve_initialized(connection, settings, ui, provider, cache_directory)
        }
        ProviderSettings::Anthropic {
            model,
            effort,
            thinking,
            speed,
            document,
        } => {
            let provider = AnthropicProvider::new(
                OutputOptions::new(
                    AnthropicModel {
                        model,
                        effort,
                        thinking,
                        speed,
                    },
                    document,
                ),
                settings.source_language.clone(),
                settings.translation_limits.output_kib,
                key_directory,
            )?;
            serve_initialized(connection, settings, ui, provider, cache_directory)
        }
        ProviderSettings::OpenAiApi(options) => {
            let provider = OpenAiApiProvider::new(
                options.into(),
                settings.source_language.clone(),
                settings.translation_limits.output_kib,
                key_directory,
            )?;
            serve_initialized(connection, settings, ui, provider, cache_directory)
        }
        ProviderSettings::OpenAiCompatible {
            base_url,
            model,
            effort,
            document,
        } => {
            let provider = CompatibleProvider::new(
                &base_url,
                OutputOptions::new(CompatibleModel { model, effort }, document),
                settings.source_language.clone(),
                settings.translation_limits.output_kib,
                key_directory,
            )?;
            serve_initialized(connection, settings, ui, provider, cache_directory)
        }
        ProviderSettings::DeepL {} => {
            let provider = DeepLProvider::new(
                &settings.source_language,
                settings.translation_limits.output_kib,
                key_directory,
            )?;
            serve_initialized(connection, settings, ui, provider, cache_directory)
        }
        ProviderSettings::GoogleTranslate {} => {
            let provider = GoogleProvider::new(
                &settings.source_language,
                settings.translation_limits.output_kib,
                key_directory,
            )?;
            serve_initialized(connection, settings, ui, provider, cache_directory)
        }
        ProviderSettings::PlamoTranslate { base_url, model } => {
            let provider = PlamoProvider::new(
                &base_url,
                model,
                settings.source_language.clone(),
                settings.translation_limits.output_kib,
                key_directory,
            )?;
            serve_initialized(connection, settings, ui, provider, cache_directory)
        }
    }
}

/// Waits for `initialize`. Request parameters never enter startup diagnostics.
fn wait_for_initialize(connection: &Transport) -> ServerResult<(RequestId, Value)> {
    loop {
        match connection.receiver.recv()? {
            Message::Request(request) if request.method == Initialize::METHOD => {
                return Ok((request.id, request.params));
            }
            Message::Request(Request { id, method, .. }) => {
                let message = format!("expected initialize request, got request {method} ({id})");
                connection.send(
                    Response::new_err(id, ErrorCode::ServerNotInitialized as i32, message).into(),
                )?;
            }
            Message::Notification(notification) if notification.method != Exit::METHOD => (),
            message => {
                return Err(unexpected_initialization_message(
                    Initialize::METHOD,
                    message,
                ));
            }
        }
    }
}

/// Sends the initialization result and waits for the `initialized` notification.
fn finish_initialize(
    connection: &Transport,
    id: RequestId,
    initialized: InitializeResult,
) -> ServerResult<()> {
    let response = Response {
        id,
        response_result: Ok(serde_json::to_value(initialized)?),
    };
    connection.send(response.into())?;
    match connection.receiver.recv()? {
        Message::Notification(notification) if notification.method == Initialized::METHOD => Ok(()),
        message => Err(unexpected_initialization_message(
            Initialized::METHOD,
            message,
        )),
    }
}

fn unexpected_initialization_message(
    expected: &str,
    message: Message,
) -> Box<dyn Error + Send + Sync> {
    let kind = match message {
        Message::Request(Request { id, method, .. }) => format!("request {method} ({id})"),
        Message::Notification(notification) => format!("notification {}", notification.method),
        Message::Response(response) => format!("response ({})", response.id),
    };
    format!("expected {expected}, got {kind}").into()
}

/// How long the server waits for `exit` after it answers `shutdown`, as long
/// as `lsp-server` waits.
const EXIT_WAIT: Duration = Duration::from_secs(30);

/// Answers `shutdown` and waits for `exit`, as `lsp-server` does, except that
/// a response that comes between them is dropped: the client may answer a
/// request of the server, such as a choice that it closed as it stopped,
/// after it sent `shutdown`. Any other message is an error.
fn wait_for_exit(connection: &Transport, shutdown: &Request) -> ServerResult<()> {
    let _ = connection.send(Response::new_ok(shutdown.id.clone(), ()).into());
    let deadline = Instant::now() + EXIT_WAIT;
    loop {
        match connection.receiver.recv_deadline(deadline) {
            Ok(Message::Response(_)) => (),
            Ok(Message::Notification(notification)) if notification.method == Exit::METHOD => {
                return Ok(());
            }
            // The parameters may hold the text of documents and Hovers.
            Ok(Message::Request(Request { id, method, .. })) => {
                return Err(
                    format!("unexpected message during shutdown: request {method} ({id})").into(),
                );
            }
            Ok(Message::Notification(notification)) => {
                let method = notification.method;
                return Err(
                    format!("unexpected message during shutdown: notification {method}").into(),
                );
            }
            Err(RecvTimeoutError::Timeout) => {
                return Err("timed out waiting for exit notification".into());
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err("channel disconnected waiting for exit notification".into());
            }
        }
    }
}

/// Asks the user to choose a provider, apart from the workers, so that a
/// prompt left open holds up no account operation. An unanswered prompt waits
/// until the process ends.
fn prompt_setup(ui: Ui, provider: UnsetProvider) -> ServerResult<()> {
    let runtime = runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    thread::Builder::new()
        .name("setup-prompt".into())
        .spawn(move || {
            runtime.block_on(async {
                let _ = match provider.prompt(&ui).await {
                    Ok(Some(message)) => ui.inform(&message),
                    Ok(None) => Ok(()),
                    Err(error) => ui.error(&error.to_string()),
                };
            })
        })?;
    Ok(())
}

pub(crate) fn capabilities<P: TranslationProvider>() -> InitializeResult {
    let provider = P::capabilities();
    InitializeResult {
        capabilities: ServerCapabilities {
            position_encoding: Some(PositionEncodingKind::UTF16),
            text_document_sync: Some(TextDocumentSyncCapability::Options(
                TextDocumentSyncOptions {
                    open_close: Some(true),
                    change: Some(TextDocumentSyncKind::INCREMENTAL),
                    ..Default::default()
                },
            )),
            hover_provider: Some(HoverProviderCapability::Simple(true)),
            code_action_provider: Some(CodeActionProviderCapability::Options(CodeActionOptions {
                code_action_kinds: Some(vec![CodeActionKind::new(ACTION_KIND)]),
                resolve_provider: Some(false),
                ..Default::default()
            })),
            code_lens_provider: Some(CodeLensOptions {
                resolve_provider: Some(false),
            }),
            execute_command_provider: Some(ExecuteCommandOptions {
                commands: [
                    COMMAND.to_owned(),
                    RETRY_COMMAND.to_owned(),
                    LENS_TRANSLATE_COMMAND.to_owned(),
                    LENS_RETRY_COMMAND.to_owned(),
                    LENS_COMMAND.to_owned(),
                    SHOW_COMMAND.to_owned(),
                    MENU_COMMAND.to_owned(),
                    AUTOMATIC_OFF_COMMAND.to_owned(),
                    AUTOMATIC_ON_COMMAND.to_owned(),
                    OPEN_SETTINGS_COMMAND.to_owned(),
                    DOCUMENT_COMMAND.to_owned(),
                    LENS_DOCUMENT_COMMAND.to_owned(),
                    CANCEL_COMMAND.to_owned(),
                    CANCEL_ALL_COMMAND.to_owned(),
                    DELETE_COMMAND.to_owned(),
                    DELETE_DOCUMENT_COMMAND.to_owned(),
                    DELETE_ALL_COMMAND.to_owned(),
                ]
                .into_iter()
                .chain(
                    provider
                        .commands
                        .iter()
                        .map(|command| command.command.to_owned()),
                )
                .chain(provider.account_menu.map(|_| SETTINGS_COMMAND.to_owned()))
                .collect(),
                ..Default::default()
            }),
            experimental: Some(json!({"translationLsp": {"translateHover": true}})),
            ..Default::default()
        },
        server_info: Some(ServerInfo {
            name: provider.server_name.into(),
            version: Some(env!("CARGO_PKG_VERSION").into()),
        }),
    }
}

/// `cache_directory` is where `disk_cache` keeps translations, if there is
/// one.
pub(crate) fn serve_initialized<P: TranslationProvider>(
    connection: &Transport,
    settings: Settings,
    ui: Ui,
    provider: P,
    cache_directory: Option<PathBuf>,
) -> ServerResult<()> {
    let (finished_sender, finished) = bounded(WORKER_EVENT_CHANNEL_CAPACITY);
    let mut server = Server::start(finished_sender, provider, settings, ui, cache_directory)?;
    let mut stored = server.lookups.results();
    let result = (|| {
        server.publish_activity();
        loop {
            let deadline = server
                .scheduler
                .next_deadline()
                .into_iter()
                .chain(server.administrations.values().map(|work| work.deadline))
                .chain(server.activity.deadline())
                .chain(server.preview_files.deadline())
                .chain(
                    server
                        .selection
                        .as_ref()
                        .filter(|selection| server.can_start_selection(selection))
                        .and_then(|selection| selection.start),
                )
                .min()
                .map(|deadline| after(deadline.saturating_duration_since(Instant::now())))
                .unwrap_or_else(never);
            select! {
                recv(connection.receiver) -> message => match message? {
                    Message::Request(request) => {
                        if request.method == Shutdown::METHOD {
                            server.cancel_all_work(connection)?;
                            server.activity.shutdown();
                            server.preview_files.clear();
                            wait_for_exit(connection, &request)?;
                            break;
                        }
                        server.request(connection, request)?;
                    }
                    Message::Notification(notification) => {
                        if notification.method == Exit::METHOD {
                            return Err("exit received before shutdown".into());
                        }
                        server.notification(connection, notification)?;
                    }
                    Message::Response(response) => match server.ui.response(response) {
                        Some((Purpose::CreateProgress, response)) => {
                            server.activity.response(&response);
                        }
                        Some((Purpose::OpenDocument, response)) => {
                            server.preview_files.response(&server.ui, &response);
                        }
                        Some((Purpose::Card, response)) => {
                            server.card_response(connection, response)?
                        }
                        Some((Purpose::RefreshLenses, _)) => (),
                        None => (),
                    },
                },
                recv(finished) -> event => match event? {
                    WorkerEvent::Started(ticket) => server.scheduler.mark_running(ticket),
                    WorkerEvent::Finished(completion) => server.finish(connection, completion)?,
                },
                recv(stored) -> looked => match looked {
                    Ok(looked) => server.take_stored(looked)?,
                    // The thread ended or could not start: stop looking up.
                    Err(_) => {
                        server.lookups.stopped();
                        stored = never();
                    }
                },
                recv(deadline) -> _ => server.expire(connection)?,
            }
            server.dispatch().map_err(|e| e.message)?;
            server.publish_activity();
            server.refresh_running_lenses()?;
        }
        Ok(())
    })();
    // Release a worker blocked on completion before canceling and joining it.
    drop(finished);
    drop(server);
    result
}

impl Server<MockProvider> {
    #[cfg(test)]
    fn new(options: MockOptions, finished: Sender<WorkerEvent<MockContext>>) -> ServerResult<Self> {
        let mut settings = Settings::default();
        options.apply_timeouts(&mut settings);
        let (sender, _) = bounded(1);
        Self::configured(
            finished,
            MockProvider::new(options),
            settings,
            Ui::new(sender.into(), UiCapabilities::default()),
        )
    }
}

impl<P: TranslationProvider> Server<P> {
    #[cfg(test)]
    fn new_with_provider(
        finished: Sender<WorkerEvent<P::Context>>,
        provider: P,
    ) -> ServerResult<Self> {
        let (sender, _) = bounded(1);
        Self::configured(
            finished,
            provider,
            Settings::default(),
            Ui::new(sender.into(), UiCapabilities::default()),
        )
    }

    /// A server that keeps translations in memory only.
    #[cfg(test)]
    fn configured(
        finished: Sender<WorkerEvent<P::Context>>,
        provider: P,
        settings: Settings,
        ui: Ui,
    ) -> ServerResult<Self> {
        Self::start(finished, provider, settings, ui, None)
    }

    /// `cache_directory` is where `disk_cache` keeps translations, if there
    /// is one.
    fn start(
        finished: Sender<WorkerEvent<P::Context>>,
        provider: P,
        settings: Settings,
        ui: Ui,
        cache_directory: Option<PathBuf>,
    ) -> ServerResult<Self> {
        let store = Store::new(
            &settings,
            provider.identity(Output::Range),
            provider.identity(Output::Document),
            cache_directory,
        );
        let (sender, jobs) = queue::channel(settings.translation_limits.work.concurrent);
        let (admin_sender, admin_jobs) = queue::channel(1);
        let runtime = runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let worker_provider = provider.clone();
        let concurrency = settings.translation_limits.work.concurrent;
        let worker = thread::Builder::new()
            .name("translation-worker".into())
            .spawn(move || {
                runtime.block_on(worker(
                    jobs,
                    admin_jobs,
                    finished,
                    worker_provider,
                    concurrency,
                ))
            })?;
        let activity = Activity::new(ui.clone());
        let lookups = Lookups::new(
            store.clone(),
            settings.target_language.clone(),
            settings.translation_limits.cache.entries,
        );
        Ok(Self {
            provider,
            cache: Cache::new(settings.translation_limits),
            descriptions: store.for_descriptions(),
            failures: Failures::new(),
            store,
            lookups,
            settings,
            ui,
            activity,
            preview_files: PreviewFiles::default(),
            problem: None,
            administrations: HashMap::new(),
            documents: HashMap::new(),
            scheduler: Scheduler::default(),
            selection: None,
            previous_selection: None,
            adjusting_ticket: None,
            next_session: 0,
            next_ticket: 0,
            jobs: Some(sender),
            worker: Some(worker),
            admin_jobs: Some(admin_sender),
            lens_tickets: Vec::new(),
            cards: HashMap::new(),
        })
    }

    fn clear_problem(&mut self) {
        self.problem = None;
    }

    /// Whether tab translations run apart from range translations: with
    /// `provider.document`, or when they are sent in parts.
    fn separates_documents(&self) -> bool {
        self.settings.provider.separates_documents() || self.settings.document_split.enabled
    }

    fn sharing(&self) -> Sharing {
        if self.separates_documents() {
            Sharing::Never
        } else if P::capabilities().range_output_bounded {
            Sharing::UntilSent
        } else {
            Sharing::Both
        }
    }

    fn target_is_current(&self, target: &TranslationTarget) -> bool {
        self.documents.get(&target.uri).is_some_and(|document| {
            document.version == target.version
                && document.session == target.session
                && document.text().is_some()
        })
    }

    fn publish_activity(&mut self) {
        if !self.ui.capabilities.work_done_progress && !self.ui.capabilities.server_status {
            return;
        }
        if self.problem.as_ref().is_some_and(
            |ShownProblem {
                 target,
                 context: previous,
                 ..
             }| {
                !self.target_is_current(target)
                    || self.provider.context().map_or_else(
                        |_| self.provider.auth_ui_state().needs_account(),
                        |current| previous.as_ref() != Some(&current),
                    )
            },
        ) {
            self.clear_problem();
        }
        let mut activity = Work::default();
        for work in self.scheduler.translations().values() {
            if work.phase == Phase::Running {
                activity.running += 1;
            } else {
                activity.queued += 1;
            }
        }
        activity.waiting = self.selection.as_ref().is_some_and(|selection| {
            selection.start.is_some()
                && self.target_is_current(&selection.target)
                && self.range_ticket(&selection.target).is_none()
        });
        let problem = self.problem.as_ref().map(|shown| &shown.problem);
        self.activity.publish(activity, problem, Instant::now());
    }

    fn record_problem(&mut self, work: &Translation<P::Context>, problem: Problem) {
        if !self.ui.capabilities.server_status {
            return;
        }
        let context = self.provider.context().ok();
        if self.target_is_current(&work.target)
            && context
                .as_ref()
                .is_none_or(|current| work.context == *current)
        {
            self.problem = Some(ShownProblem {
                problem,
                target: work.target.clone(),
                context,
            });
        }
    }

    fn clear_previews(&mut self) {
        self.clear_problem();
        self.cache.clear();
        self.failures.clear();
    }

    /// Whether stored translations may be left to delete when the cache has
    /// none: memory keeps some, or `disk_cache` keeps them on disk.
    fn has_stored(&self) -> bool {
        !self.store.is_empty() || !self.descriptions.is_empty() || self.store.disk_enabled()
    }

    /// Whether `Delete translations of this document` has something to
    /// delete. Without the text of the document, which an edit it could not
    /// apply discards, no key of what it sends can be made.
    fn can_delete_document(&self, uri: &Uri) -> bool {
        self.documents
            .get(uri)
            .is_some_and(|document| document.text().is_some())
            && (self.cache.has_document(uri) || !self.store.is_empty() || self.store.disk_enabled())
    }

    fn check_cache(&mut self) -> RequestResult<P::Context> {
        if !self.administrations.is_empty() {
            return Err(failure(
                ErrorCode::RequestFailed,
                "An account operation is in progress",
            ));
        }
        let context = match self.provider.context() {
            Ok(context) => context,
            Err(error) => {
                if error.kind() != ErrorKind::Unavailable {
                    self.clear_previews();
                }
                return Err(provider_failure(error));
            }
        };
        self.cache.retain_context(&context);
        Ok(context)
    }

    fn request(&mut self, connection: &Transport, request: Request) -> ServerResult<()> {
        let received = Instant::now();
        self.expire(connection)?;
        let command = request.method == ExecuteCommand::METHOD;
        let id = request.id;
        if self.scheduler.pending().contains_key(&id)
            || self.scheduler.has_symbol_waiter(&id)
            || self.administration_of(&id).is_some()
        {
            // A duplicate live ID is invalid. Retire it once, allowing later reuse
            // without a completed old ticket answering a new request.
            if command {
                self.command_failure(&failure(
                    ErrorCode::InvalidRequest,
                    "Duplicate live request ID",
                ))?;
            }
            self.cancel(connection, &id, ErrorCode::InvalidRequest)
                .map_err(|error| error.message)?;
            return Ok(());
        }
        if request.method == CodeLensRequest::METHOD {
            return match parse(request.params).and_then(|params| self.collect_code_lenses(params)) {
                Ok(items) => Ok(connection.send_code_lenses(id, items)?),
                Err(error) => respond(connection, id, Err(error)),
            };
        }
        let result = match request.method.as_str() {
            CodeActionRequest::METHOD => parse(request.params)
                .and_then(|params| self.code_actions(params))
                .and_then(to_value)
                .map(Some),
            HoverRequest::METHOD => {
                parse(request.params).and_then(|params| self.hover(id.clone(), params))
            }
            PREPARE_HOVER => parse(request.params)
                .and_then(|params| self.prepare_hover(&params))
                .and_then(to_value)
                .map(Some),
            TRANSLATE_HOVER => parse(request.params)
                .and_then(|params| self.translate_hover(id.clone(), params, received)),
            ExecuteCommand::METHOD => parse(request.params)
                .and_then(|params| self.execute_command(connection, id.clone(), params)),
            _ => Err(failure(ErrorCode::MethodNotFound, "Unsupported request")),
        };
        match result {
            Ok(None) => Ok(()),
            Ok(Some(value)) => respond(connection, id, Ok(value)),
            Err(error) => {
                if command {
                    self.command_failure(&error)?;
                }
                respond(connection, id, Err(error))
            }
        }
    }

    fn command_failure(&self, error: &ResponseError) -> ServerResult<()> {
        if error.code != ErrorCode::RequestCanceled as i32
            && error.code != ErrorCode::ContentModified as i32
        {
            self.ui.error(&error.message)?;
        }
        Ok(())
    }

    fn code_actions(&mut self, params: CodeActionParams) -> RequestResult<Vec<CodeAction>> {
        if params.context.only.as_ref().is_some_and(|kinds| {
            !kinds.iter().any(|kind| {
                let kind = kind.as_str();
                kind.is_empty()
                    || ACTION_KIND == kind
                    || ACTION_KIND.starts_with(&format!("{kind}."))
            })
        }) {
            return Ok(Vec::new());
        }
        let state = self.provider.auth_ui_state();
        if state.needs_account() {
            self.clear_problem();
        }
        self.observe_selection(&params, state);
        if !self.administrations.is_empty() {
            return self.cancel_actions(&params);
        }
        let mut actions = self.cancel_actions(&params)?;
        let menu = P::capabilities()
            .account_menu
            .map(|title| ServerCommand::Account(SETTINGS_COMMAND.into()).action(title.into()))
            .transpose()?;
        if state != AuthUiState::Ready {
            actions.extend(menu);
            return Ok(actions);
        }

        let uri = &params.text_document.uri;
        let cursor = params.range.start;
        let empty = cursor == params.range.end;
        let prose = self
            .documents
            .get(uri)
            .is_some_and(Document::supports_document_preview);
        let deletable = !self.cache.is_empty() || self.has_stored();
        let cache_is_current = (empty || (prose && deletable)) && self.check_cache().is_ok();
        let retry_range = if empty && cache_is_current {
            self.cache.failed_range(uri, cursor)
        } else {
            None
        };
        let Some(document) = self.documents.get(uri) else {
            return Ok(actions);
        };

        // Zed lists the actions of the server that answers first first, which
        // is this one. In code, the menu therefore appears only where a failed
        // translation may need it, to stay out of the way of other servers.
        if prose || retry_range.is_some() {
            actions.extend(menu);
        }
        let mut translations = Vec::new();
        let target = |range| TranslationTarget {
            uri: uri.clone(),
            version: document.version,
            session: document.session,
            range,
            target_language: self.settings.target_language.clone(),
        };
        let mut add_action = |range: Range,
                              command: fn(TranslationTarget) -> ServerCommand,
                              title: String|
         -> RequestResult<()> {
            translations.push(command(target(range)).action(title)?);
            Ok(())
        };
        if let Some(range) = retry_range
            && document.selection(range).is_ok_and(|text| {
                text.len() <= self.settings.translation_limits.input_kib.hover.bytes()
            })
            && !self.scheduler.translations().values().any(|work| {
                &work.target.uri == uri
                    && work.target.range == range
                    && work.serves(Output::Range, self.sharing())
            })
        {
            add_action(
                range,
                ServerCommand::Retry,
                format!(
                    "Retry translation of lines {}-{}",
                    range.start.line + 1,
                    range.end.line + 1
                ),
            )?;
        }
        let enabled = |feature| self.settings.features.enables(feature, document.language);
        if enabled(Feature::SelectionAction)
            && document.selection(params.range).is_ok_and(|text| {
                text.len() <= self.settings.translation_limits.input_kib.hover.bytes()
            })
        {
            add_action(
                params.range,
                ServerCommand::TranslateSelection,
                format!(
                    "Translate selection to {}",
                    language::display(&self.settings.target_language)
                ),
            )?;
        }
        if enabled(Feature::DocumentAction) && prose && self.ui.capabilities.show_document {
            let (range, subject) = if params.range.start == params.range.end {
                (document.full_range(), "document")
            } else {
                (Some(params.range), "selection")
            };
            if let Some(range) = range
                && document.selection(range).is_ok()
            {
                add_action(
                    range,
                    ServerCommand::OpenTab,
                    format!(
                        "Translate {subject} to {} and open in tab",
                        language::display(&self.settings.target_language)
                    ),
                )?;
            }
        }
        translations.extend(actions);

        if prose && cache_is_current {
            if empty
                && let Some(text) = document.text()
                && let Ok(offset) = document.offset(cursor)
                && let Some(range) = self.cache.visible_range(uri, cursor, |preview| {
                    hover_eligible(preview, cursor, &text[offset..])
                })
            {
                translations.push(ServerCommand::DeleteTranslation(target(range)).action(
                    format!(
                        "Delete translation of lines {}-{}",
                        range.start.line + 1,
                        range.end.line + 1,
                    ),
                )?);
            }
            if self.can_delete_document(uri) {
                translations.push(
                    ServerCommand::DeleteDocumentTranslations(uri.clone())
                        .action(menu::DELETE_DOCUMENT.into())?,
                );
            }
            if !self.cache.is_empty() || self.has_stored() {
                translations
                    .push(ServerCommand::DeleteAllTranslations.action(menu::DELETE_ALL.into())?);
            }
        }
        Ok(translations)
    }

    /// Reads the same response through the LSP types for server tests.
    #[cfg(test)]
    fn code_lenses(&mut self, params: CodeLensParams) -> RequestResult<Vec<CodeLens>> {
        parse(to_value(self.collect_code_lenses(params)?)?)
    }

    /// The CodeLenses of a document. Markdown and Plain Text get the menu on
    /// a line above the first one, with the tab translation of the document.
    /// In code, a comment gets Translate until it has a translation, a
    /// failure, or one in progress, and each comment ends with Settings, which
    /// opens the menu. Unless `inline_comment_lens` is on, a comment that
    /// shares a line with code gets no lenses, even for a selection within
    /// it. With `comment_lens` off, only translations, failures and work
    /// in progress get a line, and the menu goes above the first line, as
    /// in Markdown.
    /// A translation shows its first line, and a dictionary entry its term and
    /// first meaning; either line shows all of it. A failure gets Retry; and
    /// one in progress, Cancel. With `comment_lens`, the comments with
    /// nothing yet are looked up in the stored translations, and CodeLenses
    /// are asked for again when one is found.
    fn collect_code_lenses(&mut self, params: CodeLensParams) -> RequestResult<Vec<LensItem>> {
        let uri = params.text_document.uri;
        let limit = Duration::from_millis(self.settings.comment_parse_timeout_ms);
        let Some(document) = self.documents.get_mut(&uri) else {
            return Ok(Vec::new());
        };
        let prose = document.language.is_some_and(Language::is_prose);
        let comment_lines = !prose
            && self
                .settings
                .features
                .enables(Feature::CommentLens, document.language);
        let hide_inline = !prose
            && !self
                .settings
                .features
                .enables(Feature::InlineCommentLens, document.language);
        if comment_lines {
            document.read_comment_ranges(&uri, limit);
            report_comment_failure(&self.ui, &uri, document)?;
        }
        let context = self.provider.context().ok();
        // As in Hover, results of another account or key are not shown.
        if let Some(context) = &context {
            self.cache.retain_context(context);
        }
        let document = &self.documents[&uri];
        let (version, session) = (document.version, document.session);
        let ready = context.is_some();
        let translates = ready
            && self
                .settings
                .features
                .enables(Feature::SelectionAction, document.language);
        let target = |range| {
            Some([LensArgument::Target(TranslationTarget {
                uri: uri.clone(),
                version,
                session,
                range,
                target_language: self.settings.target_language.clone(),
            })])
        };
        // Zed shows the CodeLenses of one line on one line, separated by `|`.
        let mut lenses = Vec::new();
        if ready {
            for (range, kind) in self.cache.lenses(&uri) {
                match kind {
                    Lens::Translated(translation) => {
                        lenses.push(lens(
                            range,
                            label_shown(lens_title(translation), self.ui.capabilities.theme_icons),
                            SHOW_COMMAND,
                            target(range),
                        ));
                    }
                    Lens::Failed => {
                        lenses.push(lens(
                            range,
                            "Translation failed".into(),
                            SHOW_COMMAND,
                            target(range),
                        ));
                        lenses.push(lens(
                            range,
                            "Retry".into(),
                            LENS_RETRY_COMMAND,
                            target(range),
                        ));
                    }
                }
            }
            let mut running: Vec<_> = self
                .scheduler
                .translations()
                .iter()
                .filter(|(_, work)| {
                    work.owners.range_output()
                        && work.target.uri == uri
                        && self.target_is_current(&work.target)
                })
                .collect();
            running.sort_by_key(|(ticket, _)| **ticket);
            for (&ticket, work) in running {
                let range = work.target.range;
                lenses.push(lens(range, "Translating…".into(), LENS_COMMAND, None));
                lenses.push(lens(
                    range,
                    "Cancel".into(),
                    CANCEL_COMMAND,
                    Some([LensArgument::Ticket(ticket)]),
                ));
            }
        }
        if prose {
            let tab = match document.full_range() {
                Some(range)
                    if ready
                        && self.ui.capabilities.show_document
                        && document.supports_document_preview()
                        && self
                            .settings
                            .features
                            .enables(Feature::DocumentAction, document.language) =>
                {
                    target(range)
                }
                _ => None,
            };
            let mut menu = self.menu_lenses(tab);
            menu.append(&mut lenses);
            return Ok(menu);
        }
        if !comment_lines && lenses.is_empty() {
            return Ok(self.menu_lenses(None));
        }
        if hide_inline && !comment_lines {
            let document = self.documents.get_mut(&uri).unwrap();
            document.read_comment_ranges(&uri, limit);
            report_comment_failure(&self.ui, &uri, document)?;
        }
        let document = &self.documents[&uri];
        if hide_inline {
            lenses.retain(|lens| !document.inside_inline_comment(lens.range));
        }
        let mut ranges: Vec<Range> = Vec::new();
        let mut seen = HashSet::new();
        for lens in &lenses {
            if seen.insert(lens.range) {
                ranges.push(lens.range);
            }
        }
        if comment_lines {
            for comment in document.comment_ranges() {
                if hide_inline && comment.inline {
                    continue;
                }
                let range = comment.range;
                if seen.insert(range) {
                    if translates {
                        lenses.push(lens(
                            range,
                            "Translate".into(),
                            LENS_TRANSLATE_COMMAND,
                            target(range),
                        ));
                    }
                    ranges.push(range);
                }
            }
        }
        let menu = LensCommand {
            title: "Settings".into(),
            command: MENU_COMMAND,
            arguments: Some([LensArgument::Document(uri.clone())]),
        };
        lenses.extend(ranges.into_iter().map(|range| LensItem {
            range,
            command: menu.clone(),
        }));
        if !comment_lines {
            let mut menu = self.menu_lenses(None);
            menu.append(&mut lenses);
            return Ok(menu);
        }
        if let Some(context) = context {
            self.look_up_stored(&uri, context);
        }
        Ok(lenses)
    }

    /// Asks the editor for CodeLenses again when the range translations in
    /// progress change, so that their Cancel lenses come and go.
    fn refresh_running_lenses(&mut self) -> ServerResult<()> {
        let mut tickets: Vec<u64> = self
            .scheduler
            .translations()
            .iter()
            .filter(|(_, work)| work.owners.range_output())
            .map(|(ticket, _)| *ticket)
            .collect();
        tickets.sort_unstable();
        if tickets != self.lens_tickets {
            self.lens_tickets = tickets;
            self.ui.refresh_lenses()?;
        }
        Ok(())
    }

    fn hover(&mut self, id: RequestId, params: HoverParams) -> RequestResult<Option<Value>> {
        // The response deadline also covers reading the comments.
        let received = Instant::now();
        // Invalidate stale previews before reading them. Only translation targets
        // propagate authorization failures; unrelated Hover requests return null.
        let authorization = self.check_cache();
        let position = params.text_document_position_params;
        let Some(document) = self.documents.get_mut(&position.text_document.uri) else {
            return Ok(Some(Value::Null));
        };
        let Some(text) = document.text() else {
            return Ok(Some(Value::Null));
        };
        let Ok(offset) = document.offset(position.position) else {
            return Ok(Some(Value::Null));
        };
        let eligible = |preview: &Preview<P::Context>| {
            hover_eligible(preview, position.position, &text[offset..])
        };
        let markup = self.ui.capabilities.markup();
        let icons = markup.theme_icons;
        if let Some(hover) = self.cache.hover(
            &position.text_document.uri,
            position.position,
            eligible,
            markup,
        ) {
            authorization?;
            return to_value(hover).map(Some);
        }
        if let Some(target) = self
            .scheduler
            .at(&position.text_document.uri, position.position)
        {
            return self.queue(id, target, PendingReply::Hover(position.position, received));
        }
        if let Some(hover) =
            self.cache
                .failure_hover(&position.text_document.uri, position.position, icons)
        {
            authorization?;
            return to_value(hover).map(Some);
        }
        // Turning off comment Hover prevents this request from starting a translation.
        // Symbol Hover can still read comments to check whether its position is in one.
        if !self
            .settings
            .features
            .enables(Feature::CommentHover, document.language)
        {
            return Ok(Some(Value::Null));
        }
        let range = document.comment_range(
            &position.text_document.uri,
            offset,
            Duration::from_millis(self.settings.comment_parse_timeout_ms),
        );
        report_comment_failure(&self.ui, &position.text_document.uri, document)?;
        let Some(range) = range else {
            return Ok(Some(Value::Null));
        };
        if let Some(notice) = P::capabilities().comment_notice {
            return to_value(Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: format!(
                        "{}\n\n{}",
                        header(notice.title, None, icons),
                        shown(notice.body.into(), icons)
                    ),
                }),
                range: Some(range),
            })
            .map(Some);
        }
        let target = TranslationTarget {
            uri: position.text_document.uri,
            version: document.version,
            session: document.session,
            range,
            target_language: self.settings.target_language.clone(),
        };
        // Keep this request open. Its one response arrives from finish/expire/cancel.
        self.queue(id, target, PendingReply::Hover(position.position, received))
    }

    fn notification(
        &mut self,
        connection: &Transport,
        notification: lsp_server::Notification,
    ) -> ServerResult<()> {
        let result: RequestResult<()> = (|| {
            match notification.method.as_str() {
                DidOpenTextDocument::METHOD => {
                    let params: DidOpenTextDocumentParams = parse(notification.params)?;
                    let document = params.text_document;
                    self.invalidate(connection, &document.uri)?;
                    self.lookups.forget(&document.uri);
                    self.next_session += 1;
                    self.documents.insert(
                        document.uri,
                        Document::new(
                            document.version,
                            self.next_session,
                            document.language_id,
                            document.text,
                        ),
                    );
                }
                DidChangeTextDocument::METHOD => {
                    let params: DidChangeTextDocumentParams = parse(notification.params)?;
                    self.invalidate(connection, &params.text_document.uri)?;
                    if let Some(document) = self.documents.get_mut(&params.text_document.uri) {
                        document
                            .change(params.text_document.version, params.content_changes)
                            .map_err(|message| failure(ErrorCode::InvalidParams, message))?;
                    }
                }
                DidCloseTextDocument::METHOD => {
                    let params: DidCloseTextDocumentParams = parse(notification.params)?;
                    self.invalidate(connection, &params.text_document.uri)?;
                    self.documents.remove(&params.text_document.uri);
                    self.lookups.forget(&params.text_document.uri);
                }
                "window/workDoneProgress/cancel" => {
                    let params: WorkDoneProgressCancelParams = parse(notification.params)?;
                    if self.activity.matches_cancel(&params.token) {
                        self.cancel_translations(connection)?;
                    }
                }
                "$/cancelRequest" => {
                    let params: CancelParams = parse(notification.params)?;
                    let id = match params.id {
                        NumberOrString::Number(id) => RequestId::from(id),
                        NumberOrString::String(id) => RequestId::from(id),
                    };
                    self.cancel(connection, &id, ErrorCode::RequestCanceled)?;
                }
                _ => (),
            }
            Ok(())
        })();
        if let Err(error) = result {
            // Notifications have no response. Do not log their text or document contents.
            eprintln!("translation-lsp: {}", error.message);
        }
        Ok(())
    }
}

impl<P: TranslationProvider> Drop for Server<P> {
    fn drop(&mut self) {
        self.activity.shutdown();
        self.scheduler.stop_all();
        self.scheduler.stop_passages();
        for work in self.administrations.values() {
            let _ = work.stop.send(None);
        }
        self.jobs.take();
        self.admin_jobs.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn hover_eligible<C>(preview: &Preview<C>, position: Position, remaining: &str) -> bool {
    // A comment starts at its opening mark, so where the end of a comment
    // is clear, no other comment starts.
    !preview.is_comment
        || preview.range.end != position
        || remaining.chars().next().is_none_or(char::is_whitespace)
}

/// A CodeLens above `range` that runs `command`.
fn lens(
    range: Range,
    title: String,
    command: &'static str,
    arguments: Option<[LensArgument; 1]>,
) -> LensItem {
    LensItem {
        range,
        command: LensCommand {
            title,
            command,
            arguments,
        },
    }
}

/// The first line of the text that a CodeLens shows for a range, cut to fit
/// above a line of code: the translation, or the term and first meaning of a
/// dictionary entry. Cutting its result again gives the same line.
fn lens_title(text: &str) -> String {
    const LENGTH: usize = 72;
    let line = text.lines().next().unwrap_or_default();
    if line.chars().nth(LENGTH).is_some() {
        format!("{}…", line.chars().take(LENGTH).collect::<String>())
    } else {
        line.to_owned()
    }
}

/// The name of the file as the user sees it, not as the URI encodes it.
fn file_name(uri: &Uri) -> String {
    let name = uri
        .path()
        .as_estr()
        .split('/')
        .next_back()
        .unwrap_or_default();
    String::from_utf8_lossy(name.decode().as_bytes()).into_owned()
}

/// Tells the user once per open document that its comments could not be read.
/// The log names the language and the kind of failure, and nothing of the document.
fn report_comment_failure(ui: &Ui, uri: &Uri, document: &mut Document) -> RequestResult<()> {
    let Some(cause) = document.take_comment_failure() else {
        return Ok(());
    };
    let name = file_name(uri);
    // Comments are read only in registered languages.
    let language = document.language.map_or("", Language::id);
    let message = match cause {
        Failure::TimedOut => {
            eprintln!("translation-lsp: reading comments timed out (language {language:?})");
            format!(
                "Reading comments in {name} timed out. Comments in this file are not recognized until you reopen it. To allow more time, adjust comment_parse_timeout_ms in the settings."
            )
        }
        Failure::Panicked(place) => {
            let place = place.as_deref().unwrap_or("an unknown place");
            eprintln!(
                "translation-lsp: reading comments panicked (language {language:?}, at {place})"
            );
            format!(
                "Reading comments in {name} failed. Comments in this file are not recognized until you reopen it."
            )
        }
    };
    ui.warn(&message)
        .map_err(|_| failure(ErrorCode::InternalError, "Client disconnected"))
}

fn provider_failure(error: ProviderError) -> ResponseError {
    failure(
        if error.kind() == ErrorKind::Modified {
            ErrorCode::ContentModified
        } else if error.kind() == ErrorKind::Cancelled {
            ErrorCode::RequestCanceled
        } else {
            ErrorCode::RequestFailed
        },
        &error.to_string(),
    )
}

fn parse<T: DeserializeOwned>(value: Value) -> RequestResult<T> {
    serde_json::from_value(value)
        .map_err(|_| failure(ErrorCode::InvalidParams, "Invalid request parameters"))
}

fn to_value<T: Serialize>(value: T) -> RequestResult<Value> {
    serde_json::to_value(value)
        .map_err(|_| failure(ErrorCode::InternalError, "Unable to serialize response"))
}

fn failure(code: ErrorCode, message: &str) -> ResponseError {
    ResponseError {
        code: code as i32,
        message: message.into(),
        data: None,
    }
}

fn respond(
    connection: &Transport,
    id: RequestId,
    result: RequestResult<Value>,
) -> ServerResult<()> {
    let response = Response {
        id,
        response_result: result,
    };
    connection.send(response.into())?;
    Ok(())
}

#[cfg(test)]
mod anthropic_tests;
#[cfg(test)]
mod api_key_tests;
#[cfg(test)]
mod chatgpt_options_tests;
#[cfg(test)]
mod chatgpt_tests;
#[cfg(test)]
mod deletion_tests;
#[cfg(test)]
mod menu_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod tests;
