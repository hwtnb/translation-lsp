//! The server menu that the Settings CodeLens opens.

use super::{commands::Caller, *};

/// The menu message while the automatic features follow the settings.
const AUTOMATIC_ON: &str =
    "Automatic translation: On  \n(comment Hover and automatic selection translation)";
/// [`AUTOMATIC_ON`] for an editor that also has symbol Hover.
const AUTOMATIC_ON_WITH_SYMBOLS: &str = "Automatic translation: On  \n(comment Hover, symbol Hover, and automatic selection translation)";
/// The menu message after the user turned the automatic features off.
const AUTOMATIC_OFF: &str = "Automatic translation: Off until the language server restarts";
/// The button of a translation card that translates its range again.
pub(super) const RETRY: &str = "Retry translating this text";
/// The button of a translation card that removes its cached result.
pub(super) const DELETE: &str = "Delete translation";
pub(super) const DELETE_DOCUMENT: &str = "Delete translations of this document";
pub(super) const DELETE_ALL: &str = "Delete all cached translations";
const DELETE_ALL_QUESTION: &str = "Delete all cached translations? Comments and selections are translated again when you ask for them.";
const CONFIRM_DELETE: &str = "Delete";

/// The buttons of a translation card, in order.
pub(super) const TRANSLATION_BUTTONS: [&str; 2] = [RETRY, DELETE];

pub(super) enum Card {
    /// A translation, with [`TRANSLATION_BUTTONS`].
    Translation(TranslationTarget),
    /// The question whether to delete every translation, with one button
    /// that agrees.
    ConfirmDeleteAll,
    /// A menu, with the command of each choice.
    Menu(Vec<Command>),
}

/// The Markdown of a translation card around `text`. Zed draws a rule in a
/// card with no color, so the rules only set the text apart from the card's
/// header and button with space.
pub(super) fn card_message(text: &str) -> String {
    format!("---\n\n{text}\n\n---")
}

impl<P: TranslationProvider> Server<P> {
    pub(super) fn menu_message(&self) -> &'static str {
        if self.settings.features.automatic_paused() {
            AUTOMATIC_OFF
        } else if self.ui.capabilities.choose {
            AUTOMATIC_ON_WITH_SYMBOLS
        } else {
            AUTOMATIC_ON
        }
    }

    /// The titles of the server menu, each with the command it runs.
    pub(super) fn menu_choices(&self, uri: Option<&Uri>) -> RequestResult<Vec<Command>> {
        let automatic = if self.settings.features.automatic_paused() {
            (
                "Turn on automatic translation",
                ServerCommand::Automatic(true),
            )
        } else {
            (
                "Turn off automatic translation",
                ServerCommand::Automatic(false),
            )
        };
        [automatic]
            .into_iter()
            .chain(
                P::capabilities()
                    .account_menu
                    .map(|title| (title, ServerCommand::Account(SETTINGS_COMMAND.into()))),
            )
            .chain(self.ui.capabilities.opens_settings().then_some((
                if self.ui.capabilities.open_settings {
                    "Open settings"
                } else {
                    "Open Zed settings file"
                },
                ServerCommand::OpenSettings,
            )))
            .chain(uri.filter(|uri| self.can_delete_document(uri)).map(|uri| {
                (
                    DELETE_DOCUMENT,
                    ServerCommand::DeleteDocumentTranslations(uri.clone()),
                )
            }))
            .chain(
                (!self.cache.is_empty() || self.has_stored())
                    .then_some((DELETE_ALL, ServerCommand::DeleteAllTranslations)),
            )
            .map(|(title, command)| command.command(title.into()))
            .collect()
    }

    /// The menu as CodeLenses on a line above the first one, starting with
    /// the tab translation of the whole document if `tab` gives its target.
    pub(super) fn menu_lenses(&self, tab: Option<Vec<Value>>) -> Vec<CodeLens> {
        let (state, command) = if self.settings.features.automatic_paused() {
            ("Off", AUTOMATIC_ON_COMMAND)
        } else {
            ("On", AUTOMATIC_OFF_COMMAND)
        };
        let tab = tab.map(|target| {
            lens(
                Range::default(),
                "Translate in tab".into(),
                LENS_DOCUMENT_COMMAND,
                Some(target),
            )
        });
        let menu = [(format!("Auto-translate: {state}"), command)]
            .into_iter()
            .chain(
                P::capabilities()
                    .account_menu
                    .map(|title| (title.to_owned(), SETTINGS_COMMAND)),
            )
            .chain(self.ui.capabilities.opens_settings().then(|| {
                let title = if self.ui.capabilities.open_settings {
                    "Settings"
                } else {
                    "Zed settings"
                };
                (title.to_owned(), OPEN_SETTINGS_COMMAND)
            }))
            .map(|(title, command)| lens(Range::default(), title, command, None));
        let mut lenses: Vec<_> = tab.into_iter().chain(menu).collect();
        if let Some(first) = lenses.first_mut().and_then(|lens| lens.command.as_mut()) {
            first.title = format!("Translation LSP: {}", first.title);
        }
        lenses
    }

    pub(super) fn confirm_delete_all(&mut self) -> Result<(), ProviderError> {
        let (id, answers) = self.ui.show_card(
            MessageType::INFO,
            ChoiceKind::Confirm,
            DELETE_ALL_QUESTION,
            &[CONFIRM_DELETE],
        )?;
        self.cards.insert(id, (Card::ConfirmDeleteAll, answers));
        Ok(())
    }

    /// Shows a menu in a card, which stays until the user chooses one of
    /// `choices` or closes it. Nothing waits for it: the chosen command runs
    /// when the response comes.
    pub(super) fn open_menu(
        &mut self,
        message: &str,
        choices: Vec<Command>,
    ) -> Result<(), ProviderError> {
        let titles: Vec<_> = choices.iter().map(|choice| choice.title.as_str()).collect();
        let (id, answers) =
            self.ui
                .show_card(MessageType::INFO, ChoiceKind::Menu, message, &titles)?;
        self.cards.insert(id, (Card::Menu(choices), answers));
        Ok(())
    }

    /// Runs the action selected on a card that is still open.
    pub(super) fn card_response(
        &mut self,
        connection: &Connection,
        response: Response,
    ) -> ServerResult<()> {
        let Some((card, answers)) = self.cards.remove(&response.id) else {
            return Ok(());
        };

        let chosen = response
            .response_result
            .as_ref()
            .ok()
            .and_then(|value| answers.chosen(value));
        let Some(index) = chosen else {
            return Ok(());
        };
        match card {
            Card::ConfirmDeleteAll => {
                self.clear_previews();
                self.store.clear();
                self.ui.refresh_lenses()?;
            }
            Card::Translation(target) if TRANSLATION_BUTTONS.get(index) == Some(&DELETE) => {
                self.delete_translation(&target)?
            }
            Card::Translation(target) => {
                // A retry answers no request, so the card's request stands in for one.
                if let Err(error) =
                    self.queue(response.id, target, PendingReply::Retry { notice: false })
                {
                    self.ui.error(&error.message)?;
                }
            }
            Card::Menu(choices) => {
                let Some(choice) = choices.into_iter().nth(index) else {
                    return Ok(());
                };
                let params = ExecuteCommandParams {
                    command: choice.command,
                    arguments: choice.arguments.unwrap_or_default(),
                    work_done_progress_params: Default::default(),
                };
                // As before a request, so that an operation past its deadline
                // does not refuse the command.
                self.expire(connection)?;
                if let Err(error) = self.run_command(connection, Caller::Menu(response.id), params)
                {
                    self.command_failure(&error)?;
                }
            }
        }

        Ok(())
    }

    /// Restores the configured automatic features or turns them off. Turning
    /// them off cancels translations requested only by those features.
    pub(super) fn set_automatic(&mut self, connection: &Connection, on: bool) -> RequestResult<()> {
        self.settings.features.pause_automatic(!on);
        self.ui.refresh_lenses().map_err(provider_failure)?;
        if on {
            return Ok(());
        }
        self.suppress_selection();
        let tickets: Vec<u64> = self
            .scheduler
            .translations()
            .iter()
            .filter(|(_, work)| work.owners.automatic_only())
            .map(|(ticket, _)| *ticket)
            .collect();
        for ticket in tickets {
            self.cancel_range(connection, ticket, ErrorCode::RequestCanceled)?;
        }
        self.stop_symbol_hovers(connection)
    }
}
