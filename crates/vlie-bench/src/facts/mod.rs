// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The expected answers a server comparison judges against (ADR-0487): facts
//! javac derives once per project revision through
//! `tools/javac-oracle/JavacOracle.java`, the positions each scenario draws from
//! them (REQ-3951), and the checks that judge an answer against them.

mod cache;
pub(crate) mod check;
pub(crate) mod documents;
mod edits;
pub(crate) mod positions;
mod rename;
pub(crate) mod schema;

#[cfg(test)]
mod oracle_tests;

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use self::schema::{
    Block, Call, Comment, Decl, Diag, Fact, FileFact, Import, Label, Lit, Ref, ScopeFact, Select,
    Summary, SuperFact, Tag,
};

/// The oracle program, beside `tools/javac-verdict`.
fn oracle_program() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/javac-oracle/JavacOracle.java")
}

/// The javac packages the oracle reaches past the public API for.
const ORACLE_EXPORTS: &[&str] = &["jdk.compiler/com.sun.tools.javac.tree=ALL-UNNAMED"];

/// Every fact javac derived for one project revision.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Facts {
    /// The project directory the facts' relative paths resolve against.
    root: PathBuf,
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

impl Facts {
    /// Parses a facts file's text; its relative paths resolve against `root`.
    pub(crate) fn parse(root: &Path, text: &str) -> Result<Facts> {
        let mut facts = Facts {
            root: root.to_path_buf(),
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
        Ok(facts)
    }

    /// Reads a facts file.
    pub(crate) fn load(root: &Path, path: &Path) -> Result<Facts> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading facts {}", path.display()))?;
        Facts::parse(root, &text)
    }

    /// The summary line: what was compiled, and how much javac couldn't resolve.
    pub(crate) fn summary(&self) -> &Summary {
        &self.summary
    }

    /// The project directory.
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// The same facts for a copy of the project at `root`, so its sites
    /// name the copy's files.
    pub(crate) fn rebased(&self, root: &Path) -> Facts {
        Facts {
            root: root.to_path_buf(),
            ..self.clone()
        }
    }

    /// A facts-relative path as an absolute one.
    fn absolute(&self, file: &str) -> PathBuf {
        self.root.join(file)
    }

    /// An absolute path as the facts spell it, relative to the project.
    fn relative(&self, file: &Path) -> String {
        file.strip_prefix(&self.root)
            .unwrap_or(file)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// The facts file's text, one line per fact, in the order the oracle writes.
    #[cfg(test)]
    fn to_jsonl(&self) -> String {
        let mut out = String::new();
        let mut push = |fact: Fact| {
            out.push_str(&serde_json::to_string(&fact).unwrap());
            out.push('\n');
        };
        self.files.iter().cloned().for_each(|f| push(Fact::File(f)));
        self.decls.iter().cloned().for_each(|f| push(Fact::Decl(f)));
        self.blocks
            .iter()
            .cloned()
            .for_each(|f| push(Fact::Block(f)));
        self.comments
            .iter()
            .cloned()
            .for_each(|f| push(Fact::Comment(f)));
        self.refs.iter().cloned().for_each(|f| push(Fact::Ref(f)));
        self.selects
            .iter()
            .cloned()
            .for_each(|f| push(Fact::Select(f)));
        self.scopes
            .iter()
            .cloned()
            .for_each(|f| push(Fact::Scope(f)));
        self.supers
            .iter()
            .cloned()
            .for_each(|f| push(Fact::Super(f)));
        self.calls.iter().cloned().for_each(|f| push(Fact::Call(f)));
        self.imports
            .iter()
            .cloned()
            .for_each(|f| push(Fact::Import(f)));
        self.lits.iter().cloned().for_each(|f| push(Fact::Lit(f)));
        self.tags.iter().cloned().for_each(|f| push(Fact::Tag(f)));
        self.labels
            .iter()
            .cloned()
            .for_each(|f| push(Fact::Label(f)));
        self.diags.iter().cloned().for_each(|f| push(Fact::Diag(f)));
        push(Fact::Summary(self.summary.clone()));
        out
    }
}

/// Derives the facts for `project` with the JDK at `jdk_home`, or reads them
/// from `~/.cache/vlie/bench/facts/<project>-<hash>.jsonl` when the sources,
/// the classpath and the JDK are unchanged since they were derived.
///
/// Fails, naming the project, when javac reports more than `max_unresolved`
/// unresolved-symbol errors, because facts from a broken classpath would grade
/// every server against wrong answers.
pub(crate) fn derive(project: &Path, jdk_home: &Path, max_unresolved: usize) -> Result<Facts> {
    let cache = vlie_common::user_cache_dir().join("bench").join("facts");
    derive_into(project, jdk_home, max_unresolved, &cache)
}

/// [`derive()`], caching under `dir`.
fn derive_into(
    project: &Path,
    jdk_home: &Path,
    max_unresolved: usize,
    dir: &Path,
) -> Result<Facts> {
    let name = project_name(project);
    let config = vlie_project::load_project_config(project)?.with_context(|| {
        format!(
            "project {name}: no readable .vlie/project.json in {}; run `vlie sync` first",
            project.display()
        )
    })?;
    let java = jdk_home.join("bin").join("java");
    let version = java_version(&java)?;
    let key = cache::key(project, &config, &version, &oracle_program())?;
    let path = dir.join(format!("{name}-{key:032x}.jsonl"));
    if !path.is_file() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        run_oracle(&java, project, &path, max_unresolved)?;
    }
    let facts = Facts::load(project, &path)?;
    if facts.summary.unresolved > max_unresolved as u64 {
        bail!(
            "project {name}: javac reports {} unresolved-symbol errors, \
             more than the threshold {max_unresolved}",
            facts.summary.unresolved
        );
    }
    Ok(facts)
}

/// The project's directory name, which names its facts file.
fn project_name(project: &Path) -> String {
    project
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "project".into())
}

/// The whole text `java -version` prints, which names the JDK's build.
fn java_version(java: &Path) -> Result<String> {
    let output = Command::new(java)
        .arg("-version")
        .output()
        .with_context(|| format!("running {} -version; is a JDK installed?", java.display()))?;
    if !output.status.success() {
        bail!("{} -version exited with {}", java.display(), output.status);
    }
    Ok(String::from_utf8_lossy(&output.stderr).trim().to_string())
}

/// Runs the oracle, which writes `out` only when the compile is within the threshold.
fn run_oracle(java: &Path, project: &Path, out: &Path, max_unresolved: usize) -> Result<()> {
    let mut command = Command::new(java);
    for export in ORACLE_EXPORTS {
        command.arg("--add-exports").arg(export);
    }
    let output = command
        .arg(oracle_program())
        .arg(project)
        .arg(out)
        .arg("--max-unresolved")
        .arg(max_unresolved.to_string())
        .output()
        .with_context(|| format!("running {}", java.display()))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: Vec<&str> = stderr.lines().rev().take(25).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        bail!(
            "the javac oracle failed on project {} ({}):\n{}",
            project_name(project),
            output.status,
            tail.join("\n")
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::schema::{Pos, Span};
    use super::*;

    /// One fact of every kind, as the oracle writes them.
    const SAMPLE: &str = include_str!("../../tests/fixtures/facts-sample.jsonl");

    #[test]
    fn a_facts_file_round_trips_through_its_json_lines() {
        let root = Path::new("/project");
        let facts = Facts::parse(root, SAMPLE).unwrap();
        assert_eq!(facts.files.len(), 1);
        assert_eq!(facts.decls[0].name_range, Span(2, 13, 2, 14));
        assert_eq!(
            facts.refs[0].class_name.as_deref(),
            Some("java.lang.String")
        );
        assert_eq!(facts.selects[0].pos, Pos(5, 10));
        assert_eq!(facts.calls[0].paren, Some(Pos(5, 17)));
        assert_eq!(facts.summary().counts.get("compilations"), Some(&1));
        assert_eq!(facts.summary().unresolved, 1);
        assert_eq!(facts.root(), root);
        let again = Facts::parse(root, &facts.to_jsonl()).unwrap();
        assert_eq!(again, facts);
    }

    #[test]
    fn a_facts_file_without_a_summary_is_rejected() {
        let cut: String = SAMPLE.lines().take(3).map(|l| format!("{l}\n")).collect();
        let error = Facts::parse(Path::new("/p"), &cut).unwrap_err();
        assert!(error.to_string().contains("no summary line"), "{error}");
    }

    #[test]
    fn a_project_with_no_model_fails_naming_it() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("unsynced");
        std::fs::create_dir_all(&project).unwrap();
        let error = derive(&project, Path::new("/no/jdk"), 0).unwrap_err();
        assert!(error.to_string().contains("project unsynced"), "{error}");
        assert!(error.to_string().contains("vlie sync"), "{error}");
    }

    #[test]
    fn a_position_reads_as_line_and_character() {
        let at = Pos(4, 9).shifted(2);
        assert_eq!((at.line(), at.character()), (4, 11));
        assert_eq!(Span(1, 2, 3, 4).end(), Pos(3, 4));
    }

    #[test]
    fn a_path_converts_between_absolute_and_relative() {
        let facts = Facts::parse(Path::new("/project"), SAMPLE).unwrap();
        let absolute = facts.absolute("src/A.java");
        assert_eq!(absolute, Path::new("/project/src/A.java"));
        assert_eq!(facts.relative(&absolute), "src/A.java");
    }
}
