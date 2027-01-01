// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! GitHub's REST API, through the `gh` command, which reads the token.

use std::io::Write as _;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// How often a request that GitHub didn't answer is sent.
const ATTEMPTS: u32 = 3;

/// The API of one repository. Each `endpoint` continues `repos/<repository>/`.
pub struct GitHub {
    repository: String,
}

impl GitHub {
    /// Creates a client for the given `owner/repo` slug.
    pub fn new(repository: impl Into<String>) -> Self {
        Self {
            repository: repository.into(),
        }
    }

    /// The repository whose workflow runs.
    pub fn from_env() -> Result<Self> {
        let repository = std::env::var("GITHUB_REPOSITORY").context("reading GITHUB_REPOSITORY")?;
        Ok(Self::new(repository))
    }

    /// Returns the `owner/repo` slug this client targets.
    pub fn repository(&self) -> &str {
        &self.repository
    }

    /// Sends a `GET` request to `endpoint` and parses the JSON response.
    pub fn get(&self, endpoint: &str) -> Result<Value> {
        self.json(&["--method", "GET"], endpoint, None)
    }

    /// The items of every page of a list. `key` names the list in a page that
    /// is an object, as `artifacts` does.
    pub fn list(&self, endpoint: &str, key: Option<&str>) -> Result<Vec<Value>> {
        let arguments = ["--method", "GET", "--paginate", "--slurp"];
        let pages = self.json(&arguments, endpoint, None)?;
        let pages = pages.as_array().context("expected a list of pages")?;
        let mut items = Vec::new();
        for page in pages {
            let page = key.map_or(page, |key| &page[key]);
            let page = page
                .as_array()
                .with_context(|| format!("a page of {endpoint} holds no list"))?;
            items.extend(page.iter().cloned());
        }
        Ok(items)
    }

    /// Sends a `PATCH` request to `endpoint` with JSON `payload`.
    pub fn patch(&self, endpoint: &str, payload: &Value) -> Result<Value> {
        self.json(&["--method", "PATCH"], endpoint, Some(payload))
    }

    /// Sends a `DELETE` request to `endpoint`.
    pub fn delete(&self, endpoint: &str) -> Result<()> {
        self.request(&["--method", "DELETE"], endpoint, None)?;
        Ok(())
    }

    fn json(&self, arguments: &[&str], endpoint: &str, payload: Option<&Value>) -> Result<Value> {
        let output = self.request(arguments, endpoint, payload)?;
        serde_json::from_slice(&output.stdout)
            .with_context(|| format!("parsing the GitHub API response for {endpoint}"))
    }

    /// Sends a request, and repeats it while GitHub fails to answer. A refusal,
    /// with a status from 400 to 499, is final.
    fn request(
        &self,
        arguments: &[&str],
        endpoint: &str,
        payload: Option<&Value>,
    ) -> Result<Output> {
        let path = format!("repos/{}/{endpoint}", self.repository);
        let input = payload.map(Value::to_string);
        for attempt in 1.. {
            let mut command = Command::new("gh");
            command.arg("api").args(arguments).arg(&path);
            if input.is_some() {
                command.args(["--input", "-"]);
            }
            let output = pipe(command, input.as_deref())?;
            if output.status.success() {
                return Ok(output);
            }
            let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if attempt == ATTEMPTS || error.contains("(HTTP 4") {
                bail!("GitHub API request failed for {path}: {error}");
            }
            std::thread::sleep(Duration::from_secs(attempt.into()));
        }
        unreachable!("the last attempt returns")
    }
}

/// Runs `command` with `input` on its standard input.
pub fn pipe(mut command: Command, input: Option<&str>) -> Result<Output> {
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::inherit()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("running {program}"))?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        // A child that exits without reading reports through its status.
        let _ = stdin.write_all(input.as_bytes());
    }
    child
        .wait_with_output()
        .with_context(|| format!("waiting for {program}"))
}

/// Percent-encodes a query value, with `+` for a space.
pub fn encode_query(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}
