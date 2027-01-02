// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted requests and the replies produced by the capture exchange.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::path::{Path, PathBuf};

use vlie_sync_core::SyncOptions;
use vlie_sync_core::capture::{
    CaptureKit, KitError,
    exchange::{Answer, CaptureExchangeSource},
};

/// The effects of one capture exchange, with explicit request, kit, and
/// reply-failure observations. No plugin subprocess or filesystem is used.
#[derive(Default)]
pub struct MemoryCaptureExchange {
    pub requests: RefCell<BTreeMap<PathBuf, Result<String, io::ErrorKind>>>,
    pub kits: RefCell<BTreeMap<PathBuf, Result<CaptureKit, KitError>>>,
    pub requested_kits: RefCell<Vec<PathBuf>>,
    pub replies: RefCell<BTreeMap<PathBuf, Answer>>,
    pub failures: RefCell<BTreeMap<PathBuf, VecDeque<io::ErrorKind>>>,
    pub signaled: RefCell<Vec<PathBuf>>,
    pub reasons: RefCell<Vec<String>>,
}

impl CaptureExchangeSource for MemoryCaptureExchange {
    fn requests(&self, directory: &Path) -> Vec<PathBuf> {
        self.requests
            .borrow()
            .keys()
            .filter(|path| {
                path.parent() == Some(directory)
                    && path.extension().is_some_and(|ext| ext == "request")
            })
            .cloned()
            .collect()
    }

    fn read_request(&self, request: &Path) -> io::Result<String> {
        self.requests
            .borrow()
            .get(request)
            .cloned()
            .unwrap_or(Err(io::ErrorKind::NotFound))
            .map_err(io::Error::from)
    }

    fn kit_for(
        &self,
        _: &CaptureKit,
        home: &Path,
        _: &SyncOptions,
    ) -> Result<CaptureKit, KitError> {
        self.requested_kits.borrow_mut().push(home.to_path_buf());
        self.kits
            .borrow_mut()
            .remove(home)
            .expect("unexpected plugin request")
    }

    fn reply(&self, request: &Path, answer: &Answer) -> io::Result<()> {
        let error = self
            .failures
            .borrow_mut()
            .get_mut(request)
            .and_then(VecDeque::pop_front);
        if let Some(error) = error {
            return Err(error.into());
        }
        self.replies
            .borrow_mut()
            .insert(request.with_extension("answer"), answer.clone());
        self.requests
            .borrow_mut()
            .remove(request)
            .map(|_| ())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn signal_unanswered(&self, request: &Path) -> io::Result<()> {
        let request = request.to_path_buf();
        if self.requests.borrow_mut().remove(&request).is_none() {
            return Err(io::ErrorKind::NotFound.into());
        }
        self.signaled.borrow_mut().push(request);
        Ok(())
    }

    fn record_off(&self, _: &CaptureKit, reason: &str) {
        self.reasons.borrow_mut().push(reason.to_owned());
    }
}
