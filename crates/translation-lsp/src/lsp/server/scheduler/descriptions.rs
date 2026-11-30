//! The translations of what other extensions show in Hover. Their work is a
//! passage, found by what it sends and the context it is sent with, and not
//! by a range: no CodeLens, Code Action, or progress shows it, and an edit
//! does not stop it.

use crate::store::Key;

use super::*;

/// A passage in progress.
pub(in crate::lsp::server) struct Passage<C> {
    pub context: C,
    pub key: Key,
    pub cache_only: bool,
    admission_order: u64,
    pub(super) owners: Owners,
    deadline: watch::Sender<Option<Instant>>,
    started: Option<Instant>,
    limit: Duration,
    /// What to send, until it is.
    task: Option<Task<C>>,
}

impl<C> Passage<C> {
    fn new(key: Key, context: C, task: Task<C>, settings: &Settings) -> Self {
        let (deadline, _) = watch::channel(None);
        Self {
            context,
            key,
            admission_order: 0,
            cache_only: matches!(task, Task::CachedDescription { .. }),
            owners: Owners::symbol_hover(),
            deadline,
            started: None,
            limit: Duration::from_millis(settings.hover_timeout_ms),
            task: Some(task),
        }
    }

    /// Gives the passage an execution slot. Once sent, it goes on without
    /// waiters, so only its own limit ends it.
    pub(super) fn start(&mut self, ticket: u64, now: Instant) -> Job<C> {
        self.started = Some(now);
        self.deadline.send_replace(Some(now + self.limit));
        Job {
            ticket,
            deadline: self.deadline.subscribe(),
            task: self.task.take().expect("A passage starts once"),
        }
    }

    fn execution_deadline(&self) -> Option<Instant> {
        self.started.map(|start| start + self.limit)
    }

    /// Whether it goes on without waiters.
    fn retained(&self) -> bool {
        self.owners.retained() || self.task.is_none()
    }
}

/// A Hover over a symbol that waits for its passages.
pub(in crate::lsp::server) struct SymbolWaiter {
    pub document: TranslationDocument,
    pub deadline: Instant,
    /// What its Hover shows, in order.
    pub parts: Vec<SymbolPart>,
}

/// The open lifetime and version of a document.
#[derive(Clone)]
pub(in crate::lsp::server) struct TranslationDocument {
    pub uri: Uri,
    pub version: i32,
    pub session: u64,
}

pub(in crate::lsp::server) struct SymbolPart {
    /// The text sent.
    pub sent: String,
    pub state: PartState,
}

#[derive(Clone)]
pub(in crate::lsp::server) enum PartState {
    /// The passage with this ticket translates it.
    Waiting(u64),
    Translated(String),
    SameLanguage,
}

impl SymbolWaiter {
    fn tickets(&self) -> impl Iterator<Item = u64> + '_ {
        self.parts.iter().filter_map(|part| match part.state {
            PartState::Waiting(ticket) => Some(ticket),
            _ => None,
        })
    }

    fn waits_for(&self, ticket: u64) -> bool {
        self.tickets().any(|waited| waited == ticket)
    }

    pub fn complete(&self) -> bool {
        self.tickets().next().is_none()
    }
}

impl<C> Scheduler<C> {
    /// The passage in progress that sends the text of `key` with `context`.
    pub fn passage(&self, key: Key, context: &C) -> Option<u64>
    where
        C: PartialEq,
    {
        self.passages
            .iter()
            .chain(&self.deferred_passages)
            .find(|(_, passage)| passage.key == key && passage.context == *context)
            .map(|(&ticket, _)| ticket)
    }

    /// Whether another passage can be accepted. Passages leave one place of
    /// the automatic limit to comment Hover and automatic selection.
    pub fn passage_available(&self, settings: &Settings) -> bool {
        self.available(settings, true)
            && self.passages.len() < all_but_one(settings.translation_limits.work.automatic)
    }

    /// Keeps a passage until it has a waiter and space in the admission limit.
    pub fn defer_passage(
        &mut self,
        ticket: u64,
        key: Key,
        context: C,
        task: Task<C>,
        settings: &Settings,
    ) {
        self.deferred_passages
            .insert(ticket, Passage::new(key, context, task, settings));
    }

    /// Admits the oldest passages still wanted by a waiter.
    pub(super) fn admit_deferred_passages(&mut self, settings: &Settings, wanted: &HashSet<u64>) {
        // If its last ready waiter left, a queued passage must not hold the
        // slot needed to check the remaining waiter's failed keys.
        self.deferred_passages.extend(
            self.passages
                .extract_if(|ticket, passage| passage.task.is_some() && !wanted.contains(ticket)),
        );
        while self.passage_available(settings) {
            let Some((&ticket, _)) = self
                .deferred_passages
                .iter()
                .find(|(ticket, _)| wanted.contains(ticket))
            else {
                break;
            };
            let passage = self.deferred_passages.remove(&ticket).unwrap();
            self.admit_passage(ticket, passage);
        }
    }

    fn admit_passage(&mut self, ticket: u64, mut passage: Passage<C>) {
        passage.admission_order = self.next_admission();
        self.passages.insert(ticket, passage);
    }

    pub fn has_passage(&self, ticket: u64) -> bool {
        self.passages.contains_key(&ticket)
    }

    /// Whether another Hover over a symbol can wait. As with passages, they
    /// leave a place to the Hovers over ranges.
    pub fn symbol_waiter_available(&self, settings: &Settings) -> bool {
        let limit = settings.translation_limits.work.hover_waiters;
        self.pending.len() + self.symbols.len() < limit && self.symbols.len() < all_but_one(limit)
    }

    pub fn add_symbol_waiter(&mut self, id: RequestId, waiter: SymbolWaiter) {
        self.symbols.insert(id, waiter);
    }

    pub fn has_symbol_waiter(&self, id: &RequestId) -> bool {
        self.symbols.contains_key(id)
    }

    /// Removes a passage that ended. `None` for one that was stopped, and for
    /// the translation of a range.
    pub fn remove_passage(&mut self, ticket: u64) -> Option<Passage<C>> {
        let passage = self.passages.remove(&ticket)?;
        passage.deadline.send_replace(None);
        Some(passage)
    }

    /// Gives the parts that wait for `ticket` their result, and removes the
    /// waiters that then have every part, which the caller answers.
    pub fn resolve_passage(
        &mut self,
        ticket: u64,
        state: &PartState,
    ) -> Vec<(RequestId, SymbolWaiter)> {
        for waiter in self.symbols.values_mut() {
            for part in &mut waiter.parts {
                if matches!(part.state, PartState::Waiting(waited) if waited == ticket) {
                    part.state = state.clone();
                }
            }
        }
        self.take_symbol_waiters(SymbolWaiter::complete)
    }

    /// Removes the waiters of a passage that failed, which the caller
    /// answers.
    pub fn refuse_passage(&mut self, ticket: u64) -> Vec<RequestId> {
        self.refuse_symbol_waiters(|waiter| waiter.waits_for(ticket))
    }

    pub fn remove_symbol_waiter(&mut self, id: &RequestId) -> bool {
        let removed = self.symbols.remove(id).is_some();
        self.drop_unsent();
        removed
    }

    /// Removes the waiters whose deadline passed, which the caller answers.
    pub fn take_expired_symbol_waiters(&mut self, now: Instant) -> Vec<RequestId> {
        self.refuse_symbol_waiters(|waiter| waiter.deadline <= now)
    }

    /// Removes the waiters in `uri`, which the caller answers. What was sent
    /// for them goes on.
    pub fn refuse_symbol_document(&mut self, uri: &Uri) -> Vec<RequestId> {
        self.refuse_symbol_waiters(|waiter| &waiter.document.uri == uri)
    }

    /// Stops and removes the passages whose execution deadline passed.
    pub fn take_expired_passages(&mut self, now: Instant) -> Vec<(u64, Passage<C>)> {
        let tickets: Vec<_> = self
            .passages
            .iter()
            .filter(|(_, passage)| {
                passage
                    .execution_deadline()
                    .is_some_and(|deadline| deadline <= now)
            })
            .map(|(&ticket, _)| ticket)
            .collect();
        tickets
            .into_iter()
            .filter_map(|ticket| Some((ticket, self.remove_passage(ticket)?)))
            .collect()
    }

    /// Stops every passage and removes their waiters, which the caller
    /// answers.
    pub fn stop_passages(&mut self) -> Vec<RequestId> {
        for (_, passage) in self.passages.drain() {
            passage.deadline.send_replace(None);
        }
        self.deferred_passages.clear();
        self.symbols.drain().map(|(id, _)| id).collect()
    }

    /// Drops the passages that are not sent yet and that no request waits
    /// for.
    pub fn drop_unsent(&mut self) {
        let wanted: HashSet<_> = self
            .symbols
            .values()
            .flat_map(SymbolWaiter::tickets)
            .collect();
        self.passages
            .retain(|ticket, passage| passage.retained() || wanted.contains(ticket));
        self.deferred_passages
            .retain(|ticket, _| wanted.contains(ticket));
    }

    /// A waiter with failed keys needs only their disk lookups until they all
    /// succeed. Another waiter can independently request any shared passage.
    pub(super) fn ready_passages(&self, now: Instant) -> HashSet<u64> {
        let mut ready = HashSet::new();
        for waiter in self.symbols.values().filter(|waiter| waiter.deadline > now) {
            let mut checks = waiter
                .tickets()
                .filter(|ticket| {
                    self.passages
                        .get(ticket)
                        .or_else(|| self.deferred_passages.get(ticket))
                        .is_some_and(|passage| passage.cache_only)
                })
                .peekable();
            if checks.peek().is_some() {
                ready.extend(checks);
            } else {
                ready.extend(waiter.tickets());
            }
        }
        ready
    }

    pub(super) fn queued_passages<'a>(
        &'a self,
        wanted: &'a HashSet<u64>,
    ) -> impl Iterator<Item = (u64, u64)> + 'a {
        self.passages.iter().filter_map(|(&ticket, passage)| {
            (passage.task.is_some() && wanted.contains(&ticket))
                .then_some((passage.admission_order, ticket))
        })
    }

    /// The deadlines of the waiters and of the passages sent.
    pub(super) fn description_deadlines(&self) -> impl Iterator<Item = Instant> {
        let waiters = self.symbols.values().map(|waiter| waiter.deadline);
        waiters.chain(
            self.passages
                .values()
                .filter_map(Passage::execution_deadline),
        )
    }

    fn refuse_symbol_waiters(&mut self, refused: impl Fn(&SymbolWaiter) -> bool) -> Vec<RequestId> {
        let waiters = self.take_symbol_waiters(refused);
        self.drop_unsent();
        waiters.into_iter().map(|(id, _)| id).collect()
    }

    fn take_symbol_waiters(
        &mut self,
        taken: impl Fn(&SymbolWaiter) -> bool,
    ) -> Vec<(RequestId, SymbolWaiter)> {
        self.symbols.extract_if(|_, waiter| taken(waiter)).collect()
    }
}

/// The part of a limit that passages and their waiters may fill.
fn all_but_one(limit: usize) -> usize {
    limit.saturating_sub(1).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        providers::{Intent, Source, mock::MockContext},
        store::{Identity, Sent},
    };

    const URI: &str = "file:///symbol.rs";

    fn settings(work: Value) -> Settings {
        Settings::from_options(Some(json!({"translation_limits": {"work": work}}))).unwrap()
    }

    fn key(text: &str) -> Key {
        Key::new(&Identity::new("test"), "ja", "auto", Sent::Passage(text))
    }

    fn task() -> Task<MockContext> {
        Task::Translation {
            intent: Intent::Automatic,
            output: Output::Range,
            generation: 0,
            source: Source::Passage("source".into()),
            target_language: "ja".into(),
            context: MockContext,
            split: None,
            store: None,
        }
    }

    fn add_passage(scheduler: &mut Scheduler<MockContext>, ticket: u64, settings: &Settings) {
        let text = ticket.to_string();
        let passage = Passage::new(key(&text), MockContext, task(), settings);
        scheduler.admit_passage(ticket, passage);
    }

    fn add_waiter(
        scheduler: &mut Scheduler<MockContext>,
        id: i32,
        tickets: &[u64],
        deadline: Instant,
    ) {
        let parts = tickets
            .iter()
            .map(|&ticket| SymbolPart {
                sent: ticket.to_string(),
                state: PartState::Waiting(ticket),
            })
            .collect();
        let document = TranslationDocument {
            uri: URI.parse().unwrap(),
            version: 1,
            session: 1,
        };
        scheduler.add_symbol_waiter(
            id.into(),
            SymbolWaiter {
                document,
                deadline,
                parts,
            },
        );
    }

    fn add_range(
        scheduler: &mut Scheduler<MockContext>,
        ticket: u64,
        settings: &Settings,
        now: Instant,
    ) {
        let target = TranslationTarget {
            uri: URI.parse().unwrap(),
            version: 1,
            session: 1,
            range: Range::new(
                Position::new(ticket as u32, 0),
                Position::new(ticket as u32, 5),
            ),
            target_language: "ja".into(),
        };
        let prepared = PreparedTranslation {
            target,
            context: MockContext,
            is_comment: true,
            urls: Urls::default(),
            task: task(),
        };
        let request = TranslationRequest::Reply(
            (ticket as i32).into(),
            PendingReply::Hover(Position::new(ticket as u32, 2), now),
        );
        scheduler
            .insert(ticket, prepared, request, settings, now)
            .unwrap();
    }

    #[test]
    fn a_passage_is_automatic_work_that_is_retained_only_once_sent() {
        let owners = Owners::symbol_hover();
        assert!(owners.automatic_only());
        assert!(!owners.range_output() && !owners.retained());
        assert!(!owners.selection_only() && !owners.manual() && !owners.tab());

        let settings = Settings::default();
        let now = Instant::now();
        let mut scheduler = Scheduler::default();
        let (jobs, mut received) = queue::channel(2);
        add_passage(&mut scheduler, 1, &settings);
        assert!(!scheduler.passages[&1].retained());
        add_waiter(&mut scheduler, 1, &[1], now + Duration::from_secs(1));
        scheduler.dispatch(&jobs, &settings, now).unwrap();
        assert_eq!(received.try_recv().unwrap().ticket, 1);
        assert!(scheduler.passages[&1].retained());
        add_passage(&mut scheduler, 2, &settings);
        scheduler.drop_unsent();
        assert!(scheduler.passages.contains_key(&1) && !scheduler.passages.contains_key(&2));
        // Waiters do not shorten the time it may take.
        let limit = now + Duration::from_millis(settings.hover_timeout_ms);
        assert_eq!(*scheduler.passages[&1].deadline.borrow(), Some(limit));
        assert_eq!(
            scheduler.next_deadline(),
            Some(now + Duration::from_secs(1))
        );
        assert!(
            scheduler
                .take_expired_passages(limit - Duration::from_secs(1))
                .is_empty()
        );
        assert_eq!(scheduler.take_expired_passages(limit).len(), 1);
        // The slot returns only when the worker ends.
        assert_eq!(scheduler.admitted(), 1);
        scheduler.terminated(1);
        assert_eq!(scheduler.admitted(), 0);
    }

    #[test]
    fn passages_and_ranges_start_in_the_order_they_came() {
        let settings = settings(json!({"concurrent": 1}));
        let now = Instant::now();
        let mut scheduler = Scheduler::default();
        let (jobs, mut received) = queue::channel(1);
        add_passage(&mut scheduler, 1, &settings);
        add_range(&mut scheduler, 2, &settings, now);
        add_passage(&mut scheduler, 3, &settings);
        add_waiter(&mut scheduler, 4, &[1, 3], now + Duration::from_secs(1));
        for ticket in 1..=3 {
            scheduler.dispatch(&jobs, &settings, now).unwrap();
            assert_eq!(received.try_recv().unwrap().ticket, ticket);
            assert!(received.try_recv().is_err());
            scheduler.terminated(ticket);
        }
    }

    #[test]
    fn passages_belong_to_no_range() {
        let settings = Settings::default();
        let now = Instant::now();
        let uri: Uri = URI.parse().unwrap();
        let mut scheduler = Scheduler::default();
        add_passage(&mut scheduler, 1, &settings);
        add_waiter(&mut scheduler, 1, &[1], now);
        assert!(scheduler.at(&uri, Position::default()).is_none());
        assert!(scheduler.translations().is_empty() && scheduler.pending().is_empty());
        assert!(scheduler.stop_document(&uri).is_empty());
        assert!(scheduler.passages.contains_key(&1));
        // Nothing but its own text and context finds it.
        assert_eq!(scheduler.passage(key("1"), &MockContext), Some(1));
        assert_eq!(scheduler.passage(key("2"), &MockContext), None);
        // An edit refuses the waiter, and what was not sent ends with it.
        assert_eq!(scheduler.refuse_symbol_document(&uri), [1.into()]);
        assert!(scheduler.passages.is_empty());
    }

    #[test]
    fn passages_and_their_waiters_leave_a_place_to_comment_hover() {
        for (automatic, places) in [(1, 1), (2, 1), (3, 2)] {
            let settings = settings(json!({"automatic": automatic}));
            let mut scheduler = Scheduler::default();
            for ticket in 1..=places {
                assert!(scheduler.passage_available(&settings));
                add_passage(&mut scheduler, ticket, &settings);
            }
            assert!(!scheduler.passage_available(&settings));
            assert_eq!(scheduler.available(&settings, true), automatic > 1);
        }
        for (waiters, places) in [(1, 1), (2, 1), (3, 2)] {
            let settings = settings(json!({"hover_waiters": waiters}));
            let now = Instant::now();
            let mut scheduler = Scheduler::default();
            for id in 1..=places {
                assert!(scheduler.symbol_waiter_available(&settings));
                add_waiter(&mut scheduler, id, &[1], now);
            }
            assert!(!scheduler.symbol_waiter_available(&settings));
        }
    }

    #[test]
    fn a_waiter_is_complete_with_every_part_and_ends_with_one_failure() {
        let settings = Settings::default();
        let now = Instant::now();
        let mut scheduler = Scheduler::default();
        let (jobs, _received) = queue::channel(2);
        for ticket in 1..=2 {
            add_passage(&mut scheduler, ticket, &settings);
        }
        let deadline = now + Duration::from_secs(1);
        add_waiter(&mut scheduler, 1, &[1, 2, 1], deadline);
        add_waiter(&mut scheduler, 2, &[1], deadline);
        scheduler.dispatch(&jobs, &settings, now).unwrap();
        let translated = PartState::Translated("訳".into());
        scheduler.remove_passage(1).unwrap();
        let complete = scheduler.resolve_passage(1, &translated);
        assert_eq!(complete.len(), 1);
        assert_eq!(complete[0].0, 2.into());
        assert!(scheduler.has_symbol_waiter(&1.into()));
        scheduler.remove_passage(2).unwrap();
        assert_eq!(scheduler.refuse_passage(2), [1.into()]);
        assert!(scheduler.symbols.is_empty());
    }

    #[test]
    fn a_queued_symbol_waiter_expires_without_any_execution_deadline() {
        let settings = settings(json!({"concurrent": 1}));
        let now = Instant::now();
        let deadline = now + Duration::from_millis(settings.hover_timeout_ms);
        let mut scheduler = Scheduler::default();
        add_passage(&mut scheduler, 1, &settings);
        add_waiter(&mut scheduler, 1, &[1], deadline);
        assert!(scheduler.passages[&1].execution_deadline().is_none());
        assert!(scheduler.take_expired_symbol_waiters(now).is_empty());
        assert_eq!(scheduler.next_deadline(), Some(deadline));
        assert_eq!(scheduler.take_expired_symbol_waiters(deadline), [1.into()]);
        assert!(scheduler.passages.is_empty());
    }

    #[test]
    fn a_comment_hover_join_counts_live_symbol_waiters() {
        let settings = settings(json!({"hover_waiters": 2}));
        let now = Instant::now();
        let mut scheduler = Scheduler::default();
        add_range(&mut scheduler, 1, &settings, now);
        add_waiter(&mut scheduler, 2, &[2], now + Duration::from_secs(1));
        let request =
            TranslationRequest::Reply(3.into(), PendingReply::Hover(Position::new(1, 2), now));
        let error = scheduler.join(1, request, &settings, now).unwrap_err();
        assert_eq!(error.message, "Too many pending Hover requests");
    }

    #[test]
    fn a_queued_passage_counts_toward_the_shared_admission_limit() {
        let settings =
            settings(json!({"admitted": 2, "concurrent": 1, "documents": 1, "automatic": 1}));
        let mut scheduler = Scheduler::default();
        add_passage(&mut scheduler, 1, &settings);
        add_range(&mut scheduler, 2, &settings, Instant::now());
        assert!(scheduler.passages[&1].execution_deadline().is_none());
        assert_eq!(scheduler.admitted(), 2);
        assert!(!scheduler.available(&settings, false));
    }
}
