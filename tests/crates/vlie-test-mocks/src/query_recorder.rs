// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Databases whose query work a test reads from Salsa events and the storage log.

use std::fmt::Debug;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::Mutex;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};
use vlie_salsa::VlieDatabase;

/// The queries a database executed, in order, while it holds a list.
pub type QueryLog = Arc<Mutex<Option<Vec<String>>>>;

/// Records the Salsa events of an explicitly observed database, and can
/// collect query executions of independent storages through the trace log.
#[derive(Clone)]
pub struct QueryRecorder {
    log: QueryLog,
}

impl QueryRecorder {
    /// A recorder that pushes each query its database executes onto `log`.
    pub fn new(log: QueryLog) -> Self {
        Self { log }
    }

    /// The Salsa event callback for the database being observed.
    pub fn hook(&self) -> impl Fn(salsa::Event) + Send + Sync + 'static {
        let log = Arc::clone(&self.log);
        move |event| {
            if let salsa::EventKind::WillExecute { .. } = event.kind
                && let Some(log) = log.lock().as_mut()
            {
                log.push(format!("Event: {event:?}"));
            }
        }
    }

    /// Runs `work` with the storage trace enabled and collects each newly
    /// created storage's executions. For a trial operation the new storages
    /// are its drafts. An idle storage has an empty list; workspace events
    /// still go to its own hook.
    pub fn observe_drafts<R>(&self, work: impl FnOnce() -> R) -> (R, Vec<Vec<String>>) {
        let storages = StorageLog::default();
        let result = tracing::subscriber::with_default(storages.clone(), work);
        let records = std::mem::take(&mut *storages.0.lock());
        (
            result,
            records.into_iter().map(|(_, queries)| queries).collect(),
        )
    }
}

type RecordedStorages = Vec<(u64, Vec<String>)>;

/// Records actual storage creation and query-execution events, preserving
/// their association even if multiple independent storages are live.
#[derive(Clone, Default)]
struct StorageLog(Arc<Mutex<RecordedStorages>>);

#[derive(Default)]
struct Fields {
    storage: Option<u64>,
    operation: Option<String>,
    query: Option<String>,
}

impl Visit for Fields {
    fn record_u64(&mut self, field: &Field, value: u64) {
        if field.name() == "storage" {
            self.storage = Some(value);
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "operation" {
            self.operation = Some(value.to_owned());
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "query" {
            self.query = Some(format!("{value:?}"));
        }
    }
}

impl Subscriber for StorageLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.target() == "vlie_salsa::storage"
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let storage = fields
            .storage
            .expect("storage trace identifies its storage");
        let mut records = self.0.lock();
        match fields.operation.as_deref() {
            Some("created") => records.push((storage, Vec::new())),
            Some("execute") => {
                let (_, queries) = records
                    .iter_mut()
                    .find(|(id, _)| *id == storage)
                    .expect("the storage creation must precede its queries");
                queries.push(fields.query.expect("query trace names the query"));
            }
            other => panic!("unknown storage trace operation: {other:?}"),
        }
    }
}

/// An empty database that pushes each query it executes onto `log` while
/// `log` holds a list.
pub fn database_with_logs(log: QueryLog) -> VlieDatabase {
    VlieDatabase::with_event_hook(QueryRecorder::new(log).hook())
}

/// An empty database that counts in `validated` each memo Salsa confirms
/// through its inputs. A memo whose inputs a revision's writes can't have
/// touched, by durability, never needs that.
pub fn database_with_validation_count(validated: Arc<AtomicUsize>) -> VlieDatabase {
    VlieDatabase::with_event_hook(move |event: salsa::Event| {
        if let salsa::EventKind::DidValidateMemoizedValue { .. } = event.kind {
            validated.fetch_add(1, Ordering::Relaxed);
        }
    })
}
