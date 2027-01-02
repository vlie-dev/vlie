// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Scripted GitHub transport for development automation.

use std::cell::{Ref, RefCell};

use vlie_xtask_core::github::{Response, Transport};

use crate::xtask_external::ScriptedCalls;

/// Request recorded at the transport boundary.
pub struct Request {
    /// Arguments passed to the GitHub CLI.
    pub arguments: Vec<String>,
    /// Full repository-relative API path.
    pub path: String,
    /// Optional JSON request body.
    pub input: Option<String>,
}

/// Scripted responses, requests and retry delays with no waiting or subprocesses.
pub struct ScriptedGitHub {
    script: RefCell<ScriptedCalls<Request, anyhow::Result<Response>>>,
    delays: RefCell<Vec<u32>>,
}

impl ScriptedGitHub {
    /// Creates a transport with the supplied consecutive outcomes.
    pub fn new(responses: impl IntoIterator<Item = anyhow::Result<Response>>) -> Self {
        Self {
            script: RefCell::new(ScriptedCalls::new(responses)),
            delays: RefCell::new(Vec::new()),
        }
    }

    /// Requests delivered so far in order.
    pub fn calls(&self) -> Ref<'_, [Request]> {
        Ref::map(self.script.borrow(), ScriptedCalls::calls)
    }

    /// Delays requested between invocations, in seconds.
    pub fn delays(&self) -> Vec<u32> {
        self.delays.borrow().clone()
    }
}

impl Transport for ScriptedGitHub {
    fn invoke(
        &self,
        arguments: &[&str],
        path: &str,
        input: Option<&str>,
    ) -> anyhow::Result<Response> {
        self.script
            .borrow_mut()
            .call(Request {
                arguments: arguments.iter().map(|arg| (*arg).to_owned()).collect(),
                path: path.to_owned(),
                input: input.map(str::to_owned),
            })
            .ok_or_else(|| anyhow::anyhow!("no scripted GitHub response"))?
    }

    fn delay(&self, seconds: u32) {
        self.delays.borrow_mut().push(seconds);
    }
}
