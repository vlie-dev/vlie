// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use parking_lot::Mutex;
use std::sync::Arc;
use vlie_salsa::TestDb;

/// Record the public Salsa execution events of a single database.
#[derive(Default)]
pub struct QueryLog(Arc<Mutex<Option<Vec<String>>>>);

impl QueryLog {
    pub fn database(&self) -> TestDb {
        TestDb::with_logs(self.0.clone())
    }

    pub fn start(&self) {
        *self.0.lock() = Some(Vec::new());
    }

    pub fn executions(&self, query: &str) -> usize {
        self.0
            .lock()
            .as_ref()
            .expect("start query log")
            .iter()
            .filter(|event| event.contains(&format!("{query}(")))
            .count()
    }
}
