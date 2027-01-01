// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The expected answers a server comparison judges against (ADR-0487): facts
//! javac derives once per project revision through
//! `tools/javac-oracle/JavacOracle.java`, the positions each scenario draws from
//! them (REQ-3951), and the checks that judge an answer against them.

mod cache;
pub mod check;
pub mod documents;
mod edits;
pub mod positions;
mod rename;
pub mod schema;

#[cfg(test)]
mod oracle_tests;

use std::io::Write as _;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};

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
/// Fails, naming the project, when javac compiled no file or the scan of one
/// stopped, because a category without its facts has no site and reports
/// nothing wrong, and when javac reports more than `max_unresolved`
/// unresolved-symbol errors, because facts from a broken classpath would grade
/// every server against wrong answers.
pub fn derive(project: &Path, jdk_home: &Path, max_unresolved: usize) -> Result<Facts> {
    let cache = vlie_core::user_cache_dir().join("bench").join("facts");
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
    let config = vlie_sync_dispatch::load_project_config(project)?.with_context(|| {
        format!(
            "project {name}: no readable .vlie/project.json in {}; run `vlie sync` first",
            project.display()
        )
    })?;
    let java = jdk_home.join("bin").join("java");
    let version = java_version(&java)?;
    let key = cache::key(project, &config, &version, &oracle_program())?;
    let path = dir.join(format!("{name}-{key:032x}.jsonl"));
    let facts = match cached(project, &path) {
        Some(facts) => facts,
        None => {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
            run_oracle(&java, project, &path, max_unresolved)?;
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
    const SAMPLE: &str = include_str!(
        "../../../../../tests/crates/vlie-bench-harness-tests/tests/fixtures/facts-sample.jsonl"
    );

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

    /// The JDK whose `java` copies the project's `oracle-output.jsonl` in
    /// place of running the oracle, and adds a line to its `oracle-runs`. It's
    /// a shell script, so the tests that use it run on Unix.
    #[cfg(unix)]
    fn stub_jdk() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/crates/vlie-bench-harness-tests/tests/fixtures/stub-jdk")
    }

    /// A synced project without sources, whose stub oracle writes `output`.
    #[cfg(unix)]
    fn stub_project(output: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".vlie")).unwrap();
        std::fs::write(
            dir.path().join(".vlie/project.json"),
            r#"{"version": 2, "modules": []}"#,
        )
        .unwrap();
        std::fs::write(dir.path().join("oracle-output.jsonl"), output).unwrap();
        dir
    }

    /// How often the stub oracle ran for `project`.
    #[cfg(unix)]
    fn runs(project: &Path) -> usize {
        std::fs::read_to_string(project.join("oracle-runs")).map_or(0, |text| text.lines().count())
    }

    #[cfg(unix)]
    const ONE_FILE: &str = r#"{"k":"file","file":"A.java","module":":app","compilation":"main","lines":1,"chars":10}
{"k":"summary","project":"p","jdk":"25","files":1,"compilations":1,"file":1,"errors":0,"unresolved":0,"max_unresolved":0}
"#;

    #[cfg(unix)]
    #[test]
    fn cached_facts_are_read_again_and_damaged_ones_are_derived_again() {
        let project = stub_project(ONE_FILE);
        let cache = tempfile::tempdir().unwrap();
        let derive = || derive_into(project.path(), &stub_jdk(), 0, cache.path());
        let first = derive().unwrap();
        assert_eq!(derive().unwrap(), first);
        assert_eq!(runs(project.path()), 1);
        let file = std::fs::read_dir(cache.path())
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let summary = ONE_FILE.lines().last().unwrap();
        for damaged in ["{\"k\":\"fi", "", summary] {
            std::fs::write(&file, damaged).unwrap();
            assert_eq!(derive().unwrap(), first, "{damaged:?}");
            assert_eq!(std::fs::read_to_string(&file).unwrap(), ONE_FILE);
        }
        assert_eq!(runs(project.path()), 4);
    }

    /// With no compiled file every category has no site, and a comparison
    /// would report nothing wrong.
    #[cfg(unix)]
    #[test]
    fn a_project_javac_compiles_no_file_of_is_rejected() {
        let project = stub_project(
            r#"{"k":"summary","project":"p","jdk":"25","files":0,"errors":0,"unresolved":0,"max_unresolved":0}"#,
        );
        let cache = tempfile::tempdir().unwrap();
        let error = derive_into(project.path(), &stub_jdk(), 0, cache.path()).unwrap_err();
        assert!(error.to_string().contains("no Java source"), "{error}");
    }

    /// A file whose scan stopped leaves its later facts out, so its answers
    /// would be judged against a part of them.
    #[cfg(unix)]
    #[test]
    fn facts_with_a_stopped_scan_are_rejected() {
        let output = ONE_FILE.replace(r#""file":1"#, r#""file":1,"scan_failures":1"#);
        let project = stub_project(&output);
        let cache = tempfile::tempdir().unwrap();
        let error = derive_into(project.path(), &stub_jdk(), 0, cache.path()).unwrap_err();
        assert!(error.to_string().contains("the scan of 1 file"), "{error}");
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
