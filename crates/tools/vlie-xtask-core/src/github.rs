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
pub struct GitHub<T = GhTransport> {
    repository: String,
    transport: T,
}

/// The result of one GitHub API transport invocation.
pub struct Response {
    /// Whether the invocation exited successfully.
    pub success: bool,
    /// Response bytes on standard output.
    pub stdout: Vec<u8>,
    /// Error details on standard error.
    pub stderr: Vec<u8>,
}

/// Executes one request and waits between transient failures.
pub trait Transport {
    /// Invokes the API with the given arguments, repository path and optional JSON body.
    ///
    /// # Errors
    /// Invoking the GitHub CLI or exchanging its request and response fails.
    fn invoke(&self, arguments: &[&str], path: &str, input: Option<&str>) -> Result<Response>;

    /// Delays a retry by the given number of seconds.
    fn delay(&self, seconds: u32);
}

/// Transport that invokes the installed `gh` program.
pub struct GhTransport;

impl Transport for GhTransport {
    fn invoke(&self, arguments: &[&str], path: &str, input: Option<&str>) -> Result<Response> {
        let mut command = Command::new("gh");
        command.arg("api").args(arguments).arg(path);
        if input.is_some() {
            command.args(["--input", "-"]);
        }
        let output = pipe(command, input)?;
        Ok(Response {
            success: output.status.success(),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }

    fn delay(&self, seconds: u32) {
        std::thread::sleep(Duration::from_secs(seconds.into()));
    }
}

impl<T: Transport + ?Sized> Transport for &T {
    fn invoke(&self, arguments: &[&str], path: &str, input: Option<&str>) -> Result<Response> {
        (*self).invoke(arguments, path, input)
    }

    fn delay(&self, seconds: u32) {
        (*self).delay(seconds);
    }
}

impl GitHub {
    /// Creates a client for the given `owner/repo` slug.
    pub fn new(repository: impl Into<String>) -> Self {
        Self::with_transport(repository, GhTransport)
    }

    /// The repository whose workflow runs.
    ///
    /// # Errors
    /// The repository environment variable is absent or invalid UTF-8.
    pub fn from_env() -> Result<Self> {
        let repository = std::env::var("GITHUB_REPOSITORY").context("reading GITHUB_REPOSITORY")?;
        Ok(Self::new(repository))
    }
}

impl<T: Transport> GitHub<T> {
    /// Creates a repository client using the supplied transport.
    pub fn with_transport(repository: impl Into<String>, transport: T) -> Self {
        Self {
            repository: repository.into(),
            transport,
        }
    }

    /// Returns the `owner/repo` slug this client targets.
    pub fn repository(&self) -> &str {
        &self.repository
    }

    /// Sends a `GET` request to `endpoint` and parses the JSON response.
    ///
    /// # Errors
    /// The request fails or the response is invalid JSON.
    pub fn get(&self, endpoint: &str) -> Result<Value> {
        self.json(&["--method", "GET"], endpoint, None, ATTEMPTS)
    }

    /// The items of every page of a list. `key` names the list in a page that
    /// is an object, as `artifacts` does.
    ///
    /// # Errors
    /// The API request fails or a response page has an invalid shape.
    pub fn list(&self, endpoint: &str, key: Option<&str>) -> Result<Vec<Value>> {
        let arguments = ["--method", "GET", "--paginate", "--slurp"];
        let pages = self.json(&arguments, endpoint, None, ATTEMPTS)?;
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
    ///
    /// # Errors
    /// The request fails or the response is invalid JSON.
    pub fn patch(&self, endpoint: &str, payload: &Value) -> Result<Value> {
        self.json(&["--method", "PATCH"], endpoint, Some(payload), ATTEMPTS)
    }

    /// Creates a resource exactly once. A transport failure may have happened
    /// after the server created it, so automatic retries could duplicate it.
    ///
    /// # Errors
    /// Creating the resource or decoding its response fails.
    pub fn post_once(&self, endpoint: &str, payload: &Value) -> Result<Value> {
        self.json(&["--method", "POST"], endpoint, Some(payload), 1)
    }

    /// Sends a `DELETE` request to `endpoint`.
    ///
    /// # Errors
    /// The request fails.
    pub fn delete(&self, endpoint: &str) -> Result<()> {
        self.request(&["--method", "DELETE"], endpoint, None, ATTEMPTS)?;
        Ok(())
    }

    fn json(
        &self,
        arguments: &[&str],
        endpoint: &str,
        payload: Option<&Value>,
        attempts: u32,
    ) -> Result<Value> {
        let output = self.request(arguments, endpoint, payload, attempts)?;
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
        attempts: u32,
    ) -> Result<Response> {
        let path = format!("repos/{}/{endpoint}", self.repository);
        let input = payload.map(Value::to_string);
        let mut attempt = 1;
        loop {
            let output = self.transport.invoke(arguments, &path, input.as_deref())?;
            if output.success {
                return Ok(output);
            }
            let error = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if attempt == attempts || error.contains("(HTTP 4") {
                bail!("GitHub API request failed for {path}: {error}");
            }
            self.transport.delay(attempt);
            attempt += 1;
        }
    }
}

/// Runs `command` with `input` on its standard input.
///
/// # Errors
/// Starting or waiting for the command fails, or a successful command cannot receive its input.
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
    let stdin = child.stdin.take();
    // Drain both output streams while delivering the request. A command may
    // write more than a pipe buffer before reading its own input.
    std::thread::scope(|scope| {
        let writer = input
            .zip(stdin)
            .map(|(input, mut stdin)| scope.spawn(move || stdin.write_all(input.as_bytes())));
        let output = child
            .wait_with_output()
            .with_context(|| format!("waiting for {program}"))?;
        if let Some(writer) = writer {
            let sent = writer
                .join()
                .map_err(|_| anyhow::anyhow!("writing input to {program} panicked"))?;
            // A child that exits without reading reports through its failed status.
            if output.status.success() {
                sent.with_context(|| format!("writing input to {program}"))?;
            }
        }
        Ok(output)
    })
}

/// Percent-encodes a query value, with `+` for a space.
pub fn encode_query(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}
