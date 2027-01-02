// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory report publication sink.

use std::cell::{Ref, RefCell};

use anyhow::Result;
use vlie_xtask_core::report::ReportSink;

use crate::xtask_external::ScriptedCalls;

/// One report destination and the complete content written to it.
#[derive(Debug, PartialEq, Eq)]
pub enum Publication {
    /// A named report file.
    File(String, String),
    /// The workflow summary.
    Summary(String),
    /// Nightly failed-job names.
    FailedJobs(String),
}

/// A report sink that records publication and scripts its errors.
pub struct MemoryReportSink(RefCell<ScriptedCalls<Publication, Result<()>>>);

impl MemoryReportSink {
    /// A sequence of publication outcomes.
    pub fn new(outcomes: impl IntoIterator<Item = Result<()>>) -> Self {
        Self(RefCell::new(ScriptedCalls::new(outcomes)))
    }

    /// Returns all publications in order.
    pub fn publications(&self) -> Ref<'_, [Publication]> {
        Ref::map(self.0.borrow(), ScriptedCalls::calls)
    }

    fn publish(&self, publication: Publication) -> Result<()> {
        self.0
            .borrow_mut()
            .call(publication)
            .ok_or_else(|| anyhow::anyhow!("no scripted report outcome"))?
    }
}

impl ReportSink for MemoryReportSink {
    fn file(&self, name: &str, content: &str) -> Result<()> {
        self.publish(Publication::File(name.to_owned(), content.to_owned()))
    }

    fn summary(&self, markdown: &str) -> Result<()> {
        self.publish(Publication::Summary(markdown.to_owned()))
    }

    fn failed_jobs(&self, names: &str) -> Result<()> {
        self.publish(Publication::FailedJobs(names.to_owned()))
    }
}
