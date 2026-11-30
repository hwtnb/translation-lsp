//! Symbol Hover: the translation of what other extensions show in Hover, such
//! as the description of a function. The extension of VS Code asks with
//! [`PREPARE_HOVER`] whether a Hover may be translated, collects what the
//! others show, and sends it with [`TRANSLATE_HOVER`].
//!
//! Each content is translated alone, so that its translation is found again
//! whatever else is shown next to it and in whatever order. A Hover without a
//! translation to show is `null`, whatever the reason.

use std::collections::VecDeque;

use lsp_types::VersionedTextDocumentIdentifier;

use super::{
    scheduler::{PartState, SymbolPart, SymbolWaiter, TranslationDocument},
    worker::StoreUse,
    *,
};
use crate::{
    config::limits::SizeSetting,
    lsp::preview::{Form, markdown::Urls},
    providers::{Intent, Kind, Source},
    store::{Content, Key, Sent},
    text::description::extract_description,
};

/// The request whether a Hover may be translated.
pub(super) const PREPARE_HOVER: &str = "translation-lsp/prepareHover";
/// The request for the translation of what other extensions show in Hover.
pub(super) const TRANSLATE_HOVER: &str = "translation-lsp/translateHover";

/// The most contents that one Hover translates, and the most bytes in them,
/// which limit what is read on the request loop.
const MAX_CONTENTS: usize = 16;
const MAX_BYTES: usize = 256 * 1024;

/// How long a text whose translation failed is not sent again.
const FAILURE_PAUSE: Duration = Duration::from_secs(5 * 60);
/// The maximum number of recent failures kept in memory.
const FAILURE_LIMIT: usize = 256;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PrepareHoverParams {
    text_document: VersionedTextDocumentIdentifier,
    position: Position,
}

#[derive(Serialize)]
pub(super) struct Prepared {
    proceed: bool,
}

#[derive(Deserialize)]
pub(super) struct TranslateHoverParams {
    #[serde(flatten)]
    place: PrepareHoverParams,
    /// The Markdown of each content, in the order it is shown.
    contents: Vec<String>,
}

/// The texts whose translation failed, with the context it failed in, until
/// they may be sent again.
pub(super) struct Failures<C> {
    failed: VecDeque<(Key, C, Instant)>,
    pause: Duration,
}

impl<C: PartialEq> Failures<C> {
    pub fn new() -> Self {
        Self {
            failed: VecDeque::new(),
            pause: FAILURE_PAUSE,
        }
    }

    fn record(&mut self, key: Key, context: C, now: Instant) {
        self.failed
            .retain(|(old, _, until)| *old != key && *until > now);
        if self.failed.len() == FAILURE_LIMIT {
            self.failed.pop_front();
        }
        self.failed.push_back((key, context, now + self.pause));
    }

    fn pauses(&self, key: Key, context: &C, now: Instant) -> bool {
        self.failed
            .iter()
            .any(|(failed_key, failed_context, until)| {
                *failed_key == key && failed_context == context && *until > now
            })
    }

    pub fn clear(&mut self) {
        self.failed.clear();
    }

    /// Changes how long later failures pause their texts.
    #[cfg(test)]
    pub fn set_pause(&mut self, pause: Duration) {
        self.pause = pause;
    }
}

/// What a Hover that may be translated is sent with.
struct Admitted<C> {
    document: TranslationDocument,
    context: C,
    generation: u64,
}

impl<P: TranslationProvider> Server<P> {
    pub(super) fn prepare_hover(&mut self, params: &PrepareHoverParams) -> RequestResult<Prepared> {
        Ok(Prepared {
            proceed: self.admit_symbol_hover(params)?.is_some(),
        })
    }

    pub(super) fn translate_hover(
        &mut self,
        id: RequestId,
        params: TranslateHoverParams,
        received: Instant,
    ) -> RequestResult<Option<Value>> {
        let deadline = received + Duration::from_millis(self.settings.hover_timeout_ms);
        let TranslateHoverParams { place, contents } = params;
        if contents.len() > MAX_CONTENTS
            || contents.iter().map(String::len).sum::<usize>() > MAX_BYTES
        {
            return Ok(Some(Value::Null));
        }
        let Some(admitted) = self.admit_symbol_hover(&place)? else {
            return Ok(Some(Value::Null));
        };
        if deadline <= Instant::now() {
            return Ok(Some(Value::Null));
        }
        let texts: Vec<_> = contents
            .iter()
            .filter_map(|content| extract_description(content))
            .collect();
        let limit = self.settings.translation_limits.input_kib.hover;
        let fits = |text: &String| limit.check(text.len(), SizeSetting::HoverInput).is_ok();
        if texts.is_empty() || !texts.iter().all(fits) {
            return Ok(Some(Value::Null));
        }

        let Some(parts) = self.find_parts(texts, &admitted, deadline) else {
            return Ok(Some(Value::Null));
        };
        let waiter = SymbolWaiter {
            document: admitted.document,
            deadline,
            parts,
        };
        if waiter.complete() {
            return self.symbol_hover(&waiter).and_then(to_value).map(Some);
        }
        // Keep this request open. Its one response arrives from
        // finish/expire/cancel.
        self.scheduler.add_symbol_waiter(id, waiter);
        self.dispatch()?;
        Ok(None)
    }

    /// What a Hover at the place is sent with, or `None` if it may not be
    /// translated.
    fn admit_symbol_hover(
        &mut self,
        place: &PrepareHoverParams,
    ) -> RequestResult<Option<Admitted<P::Context>>> {
        let uri = &place.text_document.uri;
        let Some(document) = self.documents.get(uri) else {
            return Ok(None);
        };
        let Ok(offset) = document.offset(place.position) else {
            return Ok(None);
        };
        let language = document.language;
        let enabled = language.is_some_and(|language| Feature::SymbolHover.applies_to(language))
            && self
                .settings
                .features
                .enables(Feature::SymbolHover, language);
        if document.version != place.text_document.version || !enabled {
            return Ok(None);
        }
        let Ok(context) = self.check_cache() else {
            return Ok(None);
        };
        let Ok(generation) = self.provider.admit(&context, Intent::Automatic) else {
            return Ok(None);
        };

        // A recognized comment belongs to comment Hover even when disabled.
        let limit = Duration::from_millis(self.settings.comment_parse_timeout_ms);
        let Some(document) = self.documents.get_mut(uri) else {
            return Ok(None);
        };
        let comment = document.comment_range(uri, offset, limit);
        report_comment_failure(&self.ui, uri, document)?;
        Ok(comment.is_none().then(|| Admitted {
            document: TranslationDocument {
                uri: uri.clone(),
                version: document.version,
                session: document.session,
            },
            context,
            generation,
        }))
    }

    /// Finds stored parts and checks failures before creating any work.
    fn find_parts(
        &mut self,
        texts: Vec<String>,
        admitted: &Admitted<P::Context>,
        deadline: Instant,
    ) -> Option<Vec<SymbolPart>> {
        let mut found = Vec::with_capacity(texts.len());
        let mut waits = false;
        for sent in texts {
            let key = self.description_key(Sent::Passage(&sent));
            let stored = self.stored_description(&sent, key);
            let paused =
                stored.is_none() && self.failures.pauses(key, &admitted.context, Instant::now());
            if paused && !self.descriptions.disk_enabled() {
                return None;
            }
            waits |= stored.is_none();
            found.push((sent, key, stored, paused));
        }
        if deadline <= Instant::now()
            || (waits && !self.scheduler.symbol_waiter_available(&self.settings))
        {
            return None;
        }

        Some(
            found
                .into_iter()
                .map(|(sent, key, stored, paused)| {
                    let state = stored.unwrap_or_else(|| {
                        let ticket = self
                            .scheduler
                            .passage(key, &admitted.context)
                            .unwrap_or_else(|| self.defer_passage(&sent, key, admitted, paused));
                        PartState::Waiting(ticket)
                    });
                    SymbolPart { sent, state }
                })
                .collect(),
        )
    }

    fn description_key(&self, sent: Sent<'_>) -> Key {
        self.descriptions
            .key(Output::Range, &self.settings.target_language, sent)
    }

    /// What memory keeps for the text `sent`. The worker looks on the disk.
    fn stored_description(&self, sent: &str, key: Key) -> Option<PartState> {
        if let Some(Content::Translation(translation)) = self.descriptions.peek(key) {
            return Some(PartState::Translated(translation));
        }
        let same_language = self.description_key(Sent::SameLanguage(sent));
        self.descriptions
            .peek(same_language)
            .map(|_| PartState::SameLanguage)
    }

    /// Keeps a passage until it can be admitted, and returns its ticket.
    fn defer_passage(
        &mut self,
        sent: &str,
        key: Key,
        admitted: &Admitted<P::Context>,
        cache_only: bool,
    ) -> u64 {
        self.next_ticket += 1;
        let target_language = self.settings.target_language.clone();
        let context = admitted.context.clone();
        let generation = admitted.generation;
        let task = if cache_only {
            Task::CachedDescription {
                text: sent.to_owned(),
                target_language,
                context,
                generation,
                store: self.descriptions.clone(),
            }
        } else {
            Task::Translation {
                intent: Intent::Automatic,
                output: Output::Range,
                generation,
                source: Source::Passage(sent.to_owned()),
                target_language,
                context,
                split: None,
                store: Some(StoreUse {
                    store: self.descriptions.clone(),
                    read: true,
                }),
            }
        };
        self.scheduler.defer_passage(
            self.next_ticket,
            key,
            admitted.context.clone(),
            task,
            &self.settings,
        );
        self.next_ticket
    }

    /// Ends a passage, if it was not stopped before: its waiters get its
    /// result, or nothing if it failed.
    pub(super) fn finish_passage(
        &mut self,
        connection: &Connection,
        completion: Completion<Translated<P::Context>>,
    ) -> ServerResult<()> {
        let Some(passage) = self.scheduler.remove_passage(completion.ticket) else {
            return Ok(());
        };
        let limit = self.settings.translation_limits.output_kib;
        let result = match completion.result {
            Ok(translated)
                if self.provider.context().ok().as_ref() != Some(&translated.context) =>
            {
                None
            }
            Ok(Translated {
                kind: Kind::SameLanguage,
                ..
            }) => Some(PartState::SameLanguage),
            Ok(Translated { text, .. }) if limit.check(text.len(), SizeSetting::Output).is_ok() => {
                Some(PartState::Translated(text))
            }
            Err(error)
                if error.admission_refused()
                    || matches!(error.kind(), ErrorKind::Cancelled | ErrorKind::Modified) =>
            {
                None
            }
            Ok(_) | Err(_) => {
                if !passage.cache_only {
                    self.failures
                        .record(passage.key, passage.context, Instant::now());
                }
                None
            }
        };
        match result {
            Some(state) => {
                for (id, waiter) in self.scheduler.resolve_passage(completion.ticket, &state) {
                    let hover = self.symbol_hover(&waiter).and_then(to_value);
                    respond(connection, id, hover)?;
                }
            }
            None => self.refuse_passage(connection, completion.ticket)?,
        }
        Ok(())
    }

    /// The Hover of a waiter that has every part: the translations in order,
    /// without the parts already in the target language.
    fn symbol_hover(&self, waiter: &SymbolWaiter) -> RequestResult<Option<Hover>> {
        let document = &waiter.document;
        let current = self.documents.get(&document.uri).is_some_and(|open| {
            open.version == document.version
                && open.session == document.session
                && open.text().is_some()
        });
        let (mut sent, mut translated) = (Vec::new(), Vec::new());
        for part in &waiter.parts {
            if let PartState::Translated(text) = &part.state {
                sent.push(part.sent.as_str());
                translated.push(text.as_str());
            }
        }
        if !current || translated.is_empty() || waiter.deadline <= Instant::now() {
            return Ok(None);
        }
        let Ok(context) = self.provider.context() else {
            return Ok(None);
        };

        let mut preview = Preview::new(
            context,
            Range::default(),
            translated.join("\n\n"),
            false,
            P::capabilities().hover_note,
        );
        // One translation could define a link that another refers to, so the
        // links are checked in what is shown together.
        preview.form = Form::Markdown(Urls::of_description(&sent.join("\n\n")));
        preview.hover = self.settings.hover;
        let contents = preview.contents(self.ui.capabilities.markup());
        Ok((waiter.deadline > Instant::now()).then_some(Hover {
            contents,
            range: None,
        }))
    }

    /// Ends the passages and the waiters whose deadlines passed.
    pub(super) fn expire_symbol_hovers(
        &mut self,
        connection: &Connection,
        now: Instant,
    ) -> ServerResult<()> {
        for (ticket, passage) in self.scheduler.take_expired_passages(now) {
            if !passage.cache_only {
                self.failures.record(passage.key, passage.context, now);
            }
            self.refuse_passage(connection, ticket)?;
        }
        for id in self.scheduler.take_expired_symbol_waiters(now) {
            respond(connection, id, Ok(Value::Null))?;
        }
        Ok(())
    }

    /// Stops every passage and answers those who wait for them.
    pub(super) fn stop_symbol_hovers(&mut self, connection: &Connection) -> RequestResult<()> {
        for id in self.scheduler.stop_passages() {
            answer_nothing(connection, id)?;
        }
        Ok(())
    }

    fn refuse_passage(&mut self, connection: &Connection, ticket: u64) -> ServerResult<()> {
        for id in self.scheduler.refuse_passage(ticket) {
            respond(connection, id, Ok(Value::Null))?;
        }
        Ok(())
    }
}

/// Answers a Hover over a symbol that shows nothing.
pub(super) fn answer_nothing(connection: &Connection, id: RequestId) -> RequestResult<()> {
    respond(connection, id, Ok(Value::Null))
        .map_err(|_| failure(ErrorCode::InternalError, "Client disconnected"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Identity;

    fn key(text: &str) -> Key {
        Key::new(&Identity::new("test"), "ja", "auto", Sent::Passage(text))
    }

    #[test]
    fn a_failure_pauses_its_text_in_its_context_for_five_minutes() {
        let mut failures = Failures::new();
        let now = Instant::now();
        failures.record(key("one"), 1, now);
        let last = now + Duration::from_secs(299);
        assert!(failures.pauses(key("one"), &1, now));
        assert!(failures.pauses(key("one"), &1, last));
        assert!(!failures.pauses(key("one"), &1, now + Duration::from_secs(300)));
        assert!(!failures.pauses(key("one"), &2, now));
        assert!(!failures.pauses(key("two"), &1, now));
        failures.clear();
        assert!(!failures.pauses(key("one"), &1, now));
    }

    #[test]
    fn the_oldest_failures_are_dropped_beyond_the_limit() {
        let mut failures = Failures::new();
        let now = Instant::now();
        for index in 0..257 {
            failures.record(key(&index.to_string()), 1, now);
        }
        assert_eq!(failures.failed.len(), 256);
        assert!(!failures.pauses(key("0"), &1, now));
        assert!(failures.pauses(key("1"), &1, now));
        assert!(failures.pauses(key("256"), &1, now));

        failures.record(key("1"), 1, now);
        failures.record(key("257"), 1, now);
        assert!(failures.pauses(key("1"), &1, now));
        assert!(!failures.pauses(key("2"), &1, now));
    }
}
