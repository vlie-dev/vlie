// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The expected answers a server comparison judges against (ADR-0487): facts
//! javac derives once per project revision through
//! `tools/javac-oracle/JavacOracle.java`, the positions each scenario draws from
//! them (REQ-3951), and the checks that judge an answer against them.

/// Inputs and cache keys of compiler-derived facts.
pub mod cache;
pub mod check;
pub mod documents;
mod edits;
pub use edits::{ImportRemoval, import_removal};
pub mod positions;
mod rename;
pub mod schema;

use std::io::Write as _;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use vlie_core::{OsProcessRunner, ProcessOutput, ProcessRequest, ProcessRunner};

use self::schema::{
    Block, Call, Comment, Decl, Diag, Fact, FileFact, Import, Label, Lit, Ref, ScopeFact, Select,
    Summary, SuperFact, Tag,
};

/// The oracle program, beside `tools/javac-verdict`.
fn oracle_program() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/javac-oracle/JavacOracle.java")
}

/// The javac packages the oracle reaches past the public API for.
const ORACLE_EXPORTS: &[&str] = &["jdk.compiler/com.sun.tools.javac.tree=ALL-UNNAMED"];

/// Every fact javac derived for one project revision, and where the project
/// is. The facts are shared, so a copy of the project costs its path alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Facts {
    /// The project directory the facts' relative paths resolve against.
    root: PathBuf,
    facts: Arc<FactSet>,
}

impl Deref for Facts {
    type Target = FactSet;

    fn deref(&self) -> &FactSet {
        &self.facts
    }
}

/// The facts of a facts file, by kind.
#[derive(Debug, PartialEq)]
pub struct FactSet {
    files: Vec<FileFact>,
    decls: Vec<Decl>,
    blocks: Vec<Block>,
    comments: Vec<Comment>,
    refs: Vec<Ref>,
    selects: Vec<Select>,
    scopes: Vec<ScopeFact>,
    supers: Vec<SuperFact>,
    calls: Vec<Call>,
    imports: Vec<Import>,
    lits: Vec<Lit>,
    tags: Vec<Tag>,
    labels: Vec<Label>,
    diags: Vec<Diag>,
    summary: Summary,
}

impl FactSet {
    /// Compiled files.
    pub fn files(&self) -> &[FileFact] {
        &self.files
    }

    /// Source declarations.
    pub fn decls(&self) -> &[Decl] {
        &self.decls
    }

    /// Executable bodies and blocks.
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Source comments.
    pub fn comments(&self) -> &[Comment] {
        &self.comments
    }

    /// Resolved symbol references.
    pub fn refs(&self) -> &[Ref] {
        &self.refs
    }

    /// Member selections.
    pub fn selects(&self) -> &[Select] {
        &self.selects
    }

    /// Lexical scope facts.
    pub fn scopes(&self) -> &[ScopeFact] {
        &self.scopes
    }

    /// Supertype relationships.
    pub fn supers(&self) -> &[SuperFact] {
        &self.supers
    }

    /// Method and constructor calls.
    pub fn calls(&self) -> &[Call] {
        &self.calls
    }

    /// Source imports.
    pub fn imports(&self) -> &[Import] {
        &self.imports
    }

    /// Literal expressions.
    pub fn lits(&self) -> &[Lit] {
        &self.lits
    }

    /// Documentation tags.
    pub fn tags(&self) -> &[Tag] {
        &self.tags
    }

    /// Statement labels.
    pub fn labels(&self) -> &[Label] {
        &self.labels
    }

    /// Compiler diagnostics.
    pub fn diags(&self) -> &[Diag] {
        &self.diags
    }
}

impl Facts {
    /// Parses a facts file's text; its relative paths resolve against `root`.
    pub fn parse(root: &Path, text: &str) -> Result<Facts> {
        let mut facts = FactSet {
            files: Vec::new(),
            decls: Vec::new(),
            blocks: Vec::new(),
            comments: Vec::new(),
            refs: Vec::new(),
            selects: Vec::new(),
            scopes: Vec::new(),
            supers: Vec::new(),
            calls: Vec::new(),
            imports: Vec::new(),
            lits: Vec::new(),
            tags: Vec::new(),
            labels: Vec::new(),
            diags: Vec::new(),
            summary: Summary {
                project: String::new(),
                jdk: String::new(),
                files: 0,
                errors: 0,
                unresolved: 0,
                max_unresolved: 0,
                counts: Default::default(),
            },
        };
        let mut summary = None;
        for (n, line) in text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
        {
            let fact: Fact = serde_json::from_str(line)
                .with_context(|| format!("facts line {}: {line:.200}", n + 1))?;
            match fact {
                Fact::File(f) => facts.files.push(f),
                Fact::Decl(f) => facts.decls.push(f),
                Fact::Block(f) => facts.blocks.push(f),
                Fact::Comment(f) => facts.comments.push(f),
                Fact::Ref(f) => facts.refs.push(f),
                Fact::Select(f) => facts.selects.push(f),
                Fact::Scope(f) => facts.scopes.push(f),
                Fact::Super(f) => facts.supers.push(f),
                Fact::Call(f) => facts.calls.push(f),
                Fact::Import(f) => facts.imports.push(f),
                Fact::Lit(f) => facts.lits.push(f),
                Fact::Tag(f) => facts.tags.push(f),
                Fact::Label(f) => facts.labels.push(f),
                Fact::Diag(f) => facts.diags.push(f),
                Fact::Summary(f) => summary = Some(f),
            }
        }
        facts.summary = summary.context("the facts file has no summary line; was it cut short?")?;
        Ok(Facts {
            root: root.to_path_buf(),
            facts: Arc::new(facts),
        })
    }

    /// Reads a facts file.
    pub fn load(root: &Path, path: &Path) -> Result<Facts> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading facts {}", path.display()))?;
        Facts::parse(root, &text)
    }

    /// The summary line: what was compiled, and how much javac couldn't resolve.
    pub fn summary(&self) -> &Summary {
        &self.summary
    }

    /// The project directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The same facts for a copy of the project at `root`, so its sites
    /// name the copy's files.
    pub fn rebased(&self, root: &Path) -> Facts {
        Facts {
            root: root.to_path_buf(),
            facts: Arc::clone(&self.facts),
        }
    }

    /// Fails when the facts aren't the ones their summary counts: a file cut
    /// short or damaged since it was written.
    fn check_counts(&self) -> Result<()> {
        for (kind, found) in [
            ("file", self.files.len()),
            ("decl", self.decls.len()),
            ("block", self.blocks.len()),
            ("comment", self.comments.len()),
            ("ref", self.refs.len()),
            ("select", self.selects.len()),
            ("scope", self.scopes.len()),
            ("super", self.supers.len()),
            ("call", self.calls.len()),
            ("import", self.imports.len()),
            ("lit", self.lits.len()),
            ("tag", self.tags.len()),
            ("label", self.labels.len()),
            ("diag", self.diags.len()),
        ] {
            let counted = self.summary.counts.get(kind).copied().unwrap_or(0);
            ensure!(
                found as u64 == counted,
                "the facts file holds {found} `{kind}` facts and its summary counts {counted}"
            );
        }
        Ok(())
    }

    /// A facts-relative path as an absolute one.
    pub fn absolute(&self, file: &str) -> PathBuf {
        self.root.join(file)
    }

    /// An absolute path as the facts spell it, relative to the project.
    pub fn relative(&self, file: &Path) -> String {
        file.strip_prefix(&self.root)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// The facts file's text, one line per fact: grouped by kind, each kind in
    /// the order read, and the summary last.
    ///
    /// # Errors
    /// Returns an error if a fact cannot be serialized as JSON.
    pub fn to_jsonl(&self) -> Result<String> {
        let facts = self
            .files
            .iter()
            .cloned()
            .map(Fact::File)
            .chain(self.decls.iter().cloned().map(Fact::Decl))
            .chain(self.blocks.iter().cloned().map(Fact::Block))
            .chain(self.comments.iter().cloned().map(Fact::Comment))
            .chain(self.refs.iter().cloned().map(Fact::Ref))
            .chain(self.selects.iter().cloned().map(Fact::Select))
            .chain(self.scopes.iter().cloned().map(Fact::Scope))
            .chain(self.supers.iter().cloned().map(Fact::Super))
            .chain(self.calls.iter().cloned().map(Fact::Call))
            .chain(self.imports.iter().cloned().map(Fact::Import))
            .chain(self.lits.iter().cloned().map(Fact::Lit))
            .chain(self.tags.iter().cloned().map(Fact::Tag))
            .chain(self.labels.iter().cloned().map(Fact::Label))
            .chain(self.diags.iter().cloned().map(Fact::Diag))
            .chain(std::iter::once(Fact::Summary(self.summary.clone())));
        let mut out = String::new();
        for fact in facts {
            out.push_str(&serde_json::to_string(&fact)?);
            out.push('\n');
        }
        Ok(out)
    }
}

/// Derives the facts for `project` with the JDK at `jdk_home`, or reads them
/// from `~/.cache/vlie/bench/facts/<project>-<hash>.jsonl` when the sources,
/// the classpath and the JDK are unchanged since they were derived.
///
/// Fails, naming the project, when javac compiled no file or the scan of one
/// stopped, because a category without its facts has no site and reports
/// nothing wrong, and when javac reports more than `max_unresolved`
/// unresolved-symbol errors, because facts from a broken classpath would grade
/// every server against wrong answers.
pub fn derive(project: &Path, jdk_home: &Path, max_unresolved: usize) -> Result<Facts> {
    let cache = vlie_core::user_cache_dir().join("bench").join("facts");
    derive_with(&OsProcessRunner, project, jdk_home, max_unresolved, &cache)
}

/// [`derive()`], caching under `dir` and running `java` through `runner`.
///
/// # Errors
/// Fails as [`derive()`] does.
pub fn derive_with(
    runner: &dyn ProcessRunner,
    project: &Path,
    jdk_home: &Path,
    max_unresolved: usize,
    dir: &Path,
) -> Result<Facts> {
    let name = project_name(project);
    let config = vlie_sync_dispatch::load_project_config(project)?.with_context(|| {
        format!(
            "project {name}: no readable .vlie/project.json in {}; run `vlie sync` first",
            project.display()
        )
    })?;
    let java = jdk_home.join("bin").join("java");
    let version = java_version(runner, &java)?;
    let key = cache::key(project, &config, &version, &oracle_program())?;
    let path = dir.join(format!("{name}-{key:032x}.jsonl"));
    let facts = match cached(project, &path) {
        Some(facts) => facts,
        None => {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
            run_oracle(runner, &java, project, &path, max_unresolved)?;
            let facts = Facts::load(project, &path)?;
            facts.check_counts()?;
            facts
        }
    };
    ensure!(
        !facts.files.is_empty(),
        "project {name}: javac compiled no Java source; \
         check that `vlie sync` saw every source root"
    );
    if let Some(stopped) = facts.summary.counts.get("scan_failures") {
        bail!(
            "project {name}: the scan of {stopped} file(s) stopped, which leaves their \
             facts out; {} prints each file and why",
            oracle_program().display()
        );
    }
    if facts.summary.unresolved > max_unresolved as u64 {
        bail!(
            "project {name}: javac reports {} unresolved-symbol errors, \
             more than the threshold {max_unresolved}",
            facts.summary.unresolved
        );
    }
    Ok(facts)
}

/// The facts cached at `path`, or `None` when there are none or the file is
/// damaged, which the oracle then replaces.
fn cached(project: &Path, path: &Path) -> Option<Facts> {
    if !path.is_file() {
        return None;
    }
    let read = Facts::load(project, path).and_then(|facts| {
        facts.check_counts()?;
        Ok(facts)
    });
    match read {
        Ok(facts) => Some(facts),
        Err(error) => {
            let _ = writeln!(
                std::io::stderr(),
                "deriving the facts at {} again: {error:#}",
                path.display()
            );
            None
        }
    }
}

/// The project's directory name, which names its facts file.
fn project_name(project: &Path) -> String {
    project
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".into())
}

/// The whole text `java -version` prints, which names the JDK's build.
fn java_version(runner: &dyn ProcessRunner, java: &Path) -> Result<String> {
    let output = runner
        .output(&ProcessRequest::new(java).arg("-version"))
        .with_context(|| format!("running {} -version; is a JDK installed?", java.display()))?;
    if !output.success {
        bail!("{} -version {}", java.display(), ending(&output));
    }
    Ok(String::from_utf8_lossy(&output.stderr).trim().to_string())
}

/// How a failed process ended.
fn ending(output: &ProcessOutput) -> String {
    match output.code {
        Some(code) => format!("exited with status {code}"),
        None => "was terminated by a signal".to_string(),
    }
}

/// Runs the oracle, which writes `out` only when the compile is within the threshold.
fn run_oracle(
    runner: &dyn ProcessRunner,
    java: &Path,
    project: &Path,
    out: &Path,
    max_unresolved: usize,
) -> Result<()> {
    let mut request = ProcessRequest::new(java);
    for export in ORACLE_EXPORTS {
        request = request.arg("--add-exports").arg(export);
    }
    let request = request
        .arg(oracle_program())
        .arg(project)
        .arg(out)
        .arg("--max-unresolved")
        .arg(max_unresolved.to_string());
    let output = runner
        .output(&request)
        .with_context(|| format!("running {}", java.display()))?;
    if !output.success {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(25).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        bail!(
            "the javac oracle {} on project {}:\n{}",
            ending(&output),
            project_name(project),
            tail.join("\n")
        );
    }
    Ok(())
}
