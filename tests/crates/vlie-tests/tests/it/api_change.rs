// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! One `vlie_eval` call changes a Java API with its Java and Kotlin overrides,
//! callers and references, and writes all of it or nothing (REQ-1416,
//! REQ-1417).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use serde_json::{Value, json};
use vlie_fixtures::testing::lacks;
use vlie_testsuite::McpClient;

use crate::script_cli::{run, stderr, vlie, write};

const JOB: &str = "package p;

import java.util.function.Function;

public class Job {
    public int run(int size, String name) {
        return size + name.length();
    }

    public String label() {
        return \"job\";
    }

    public static int start(Job job) {
        return job.run(1, \"java\");
    }

    public static Function<Job, String> labels() {
        return Job::label;
    }
}
";

const SLOW: &str = "package p;

public class Slow extends Job {
    @Override
    public int run(int size, String name) {
        return super.run(size, name) * 2;
    }

    @Override
    public String label() {
        return \"slow\";
    }
}
";

const QUEUE_USE: &str = "package p;

import q.Queue;

public class QueueUse {
    static int submit(Queue queue) {
        return queue.submit(new Slow(), 5) + queue.submit(new Slow());
    }
}
";

const QUEUE: &str = "package q

import p.Job

class Fast : Job() {
    override fun run(size: Int, name: String): Int = super.run(size, name) + 100

    override fun label(): String = \"fast\"
}

class Queue {
    @JvmOverloads
    fun submit(job: Job, size: Int = 3): Int = job.run(size, \"kotlin\")
}

fun named(fast: Fast): Int = fast.run(name = \"named\", size = 2)

fun defaults(queue: Queue): Int = queue.submit(Fast()) + queue.submit(size = 4, job = Fast())

fun labels(jobs: List<Job>): List<String> = jobs.map(Job::label)

fun bound(fast: Fast): () -> String = fast::label
";

const MAIN: &str = "package p;

import q.Fast;
import q.Queue;
import q.QueueKt;

public class Main {
    public static void main(String[] args) {
        Queue queue = new Queue();
        System.out.println(Job.start(new Slow()) + \" \" + QueueUse.submit(queue));
        System.out.println(QueueKt.named(new Fast()) + \" \" + QueueKt.defaults(queue));
        System.out.println(QueueKt.labels(java.util.List.of(new Job(), new Slow(), new Fast())));
        System.out.println(Job.labels().apply(new Fast()) + QueueKt.bound(new Fast()).invoke());
    }
}
";

/// The whole change: a reordered, renamed and longer parameter list, a renamed
/// method that references name, and a further default argument in front of it.
const CHANGE: &str = "tx.change_signature(
    'p.Job#run',
    name = 'execute',
    parameters = ['#1 :title', '#0', 'boolean urgent = false'],
)
tx.change_signature('p.Job#label', name = 'title')
tx.add_parameter('q.Queue#submit', 1, 'retries: Int = 0')
'changed'";

/// A trusted copy of the sources, with the configuration that trusts it.
struct Scenario {
    config: tempfile::TempDir,
    root: tempfile::TempDir,
}

impl Scenario {
    fn new() -> Self {
        let scenario = Self {
            config: tempfile::tempdir().unwrap(),
            root: tempfile::tempdir().unwrap(),
        };
        for (path, text) in [
            ("src/p/Job.java", JOB),
            ("src/p/Slow.java", SLOW),
            ("src/p/QueueUse.java", QUEUE_USE),
            ("src/p/Main.java", MAIN),
            ("src/q/Queue.kt", QUEUE),
        ] {
            write(scenario.root.path(), path, text);
        }
        let stdlib = vlie_binary_archives::detect_kotlin_stdlib();
        lacks("Kotlin standard library", stdlib.is_some());
        let dependencies: Vec<Value> = stdlib
            .into_iter()
            .map(|path| {
                json!({"id": "org.jetbrains.kotlin:kotlin-stdlib:1", "group": "org.jetbrains.kotlin",
                       "artifact": "kotlin-stdlib", "version": "1", "path": path, "scope": "compile"})
            })
            .collect();
        // A model with every library lets a name that resolves nowhere be an
        // error, as it is in a synced project.
        let model = json!({"version": 2,
            "model_features": vlie_sync_dispatch::MODEL_FEATURES,
            "build_files": {},
            "modules": [{
            "id": ":app", "path": ".", "dependencies": dependencies,
            "source_roots": [
                {"path": "src", "kind": "source", "language": "java"},
                {"path": "src", "kind": "source", "language": "kotlin"}
            ]
        }]});
        write(
            scenario.root.path(),
            ".vlie/project.json",
            &model.to_string(),
        );
        let trusted = run(
            scenario.config.path(),
            scenario.root.path(),
            &["trust", "--grant"],
        );
        assert!(trusted.status.success(), "{}", stderr(&trusted));
        scenario
    }

    /// The structured answer of one committing `vlie_eval` call.
    fn commit(&self, script: &str) -> Value {
        let mut mcp = McpClient::start(vlie(self.config.path()), self.root.path());
        let mut answer = mcp.eval(&json!({
            "script": script,
            "mode": "commit",
            "verify": "no_new_errors",
            "allow_dirty": true,
            "no_sync": true
        }));
        mcp.finish();
        answer["structuredContent"].take()
    }

    fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.root.path().join(path)).unwrap()
    }

    /// Every file below the root with its bytes.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut files = BTreeMap::new();
        let mut directories = vec![self.root.path().to_path_buf()];
        while let Some(directory) = directories.pop() {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    directories.push(path);
                } else {
                    let bytes = std::fs::read(&path).unwrap();
                    files.insert(path, bytes);
                }
            }
        }
        files
    }

    fn error_count(&self) -> usize {
        let arguments = ["check", "--no-sync", "--format", "json"];
        let output = run(self.config.path(), self.root.path(), &arguments);
        let text = String::from_utf8(output.stdout).unwrap();
        text.lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|diagnostic| diagnostic["severity"] == "error")
            .count()
    }

    /// What the program prints once kotlinc and javac accepted its sources.
    fn compile_and_run(&self, compilers: &Compilers) -> String {
        let out = tempfile::tempdir().unwrap();
        let sources = self.root.path().join("src");
        succeed(
            Command::new(&compilers.kotlinc)
                .arg(&sources)
                .args(["-Werror", "-d"])
                .arg(out.path()),
        );
        let classpath = std::env::join_paths([out.path(), &compilers.stdlib]).unwrap();
        let java = ["Job", "Slow", "QueueUse", "Main"]
            .map(|name| sources.join("p").join(name).with_extension("java"));
        succeed(
            Command::new(&compilers.javac)
                .arg("-cp")
                .arg(&classpath)
                .arg("-d")
                .arg(out.path())
                .args(java),
        );
        succeed(
            Command::new(&compilers.java)
                .arg("-cp")
                .arg(&classpath)
                .arg("p.Main"),
        )
    }
}

/// The real compilers, and the standard library their output runs on.
struct Compilers {
    kotlinc: PathBuf,
    javac: PathBuf,
    java: PathBuf,
    stdlib: PathBuf,
}

impl Compilers {
    fn find() -> Option<Self> {
        let path = std::env::var_os("PATH")?;
        let find = |name: &str| {
            std::env::split_paths(&path)
                .map(|directory| directory.join(name))
                .find(|candidate| candidate.is_file())
        };
        Some(Self {
            kotlinc: find("kotlinc")?,
            javac: find("javac")?,
            java: find("java")?,
            stdlib: vlie_binary_archives::detect_kotlin_stdlib()?,
        })
    }
}

/// The standard output of `command`, which must end successfully.
fn succeed(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// REQ-1416: the acceptance scenario. Every declaration and use follows, the
/// result has no error, and the program does what it did.
#[test]
fn one_call_changes_a_java_api_with_every_java_and_kotlin_use() {
    let scenario = Scenario::new();
    assert_eq!(scenario.error_count(), 0);
    let compilers = Compilers::find();
    let skip = lacks("kotlinc, javac and java on PATH", compilers.is_some());
    let compilers = compilers.filter(|_| !skip);
    let before = compilers.as_ref().map(|c| scenario.compile_and_run(c));

    let answer = scenario.commit(CHANGE);
    assert_eq!(answer["ok"], true, "{answer}");
    assert_eq!(answer["result"], "changed", "{answer}");
    assert_eq!(answer["tx"]["status"], "committed", "{answer}");
    assert_eq!(answer["tx"]["files_changed"], 4, "{answer}");
    assert_eq!(
        answer["tx"]["diagnostics_delta"]["introduced"],
        json!([]),
        "{answer}"
    );

    let expected = [
        // The declaration, its overrides and the calls of both.
        (
            "src/p/Job.java",
            "public int execute(String title, int size, boolean urgent)",
        ),
        ("src/p/Job.java", "job.execute(\"java\", 1, false)"),
        (
            "src/p/Slow.java",
            "public int execute(String title, int size, boolean urgent)",
        ),
        ("src/p/Slow.java", "super.execute(title, size, false)"),
        (
            "src/q/Queue.kt",
            "override fun execute(title: String, size: Int, urgent: Boolean): Int",
        ),
        ("src/q/Queue.kt", "super.execute(title, size, false)"),
        // Named arguments.
        ("src/q/Queue.kt", "title = \"named\""),
        ("src/q/Queue.kt", "size = 2"),
        // Default arguments: Kotlin calls keep leaving them out.
        (
            "src/q/Queue.kt",
            "job: Job, retries: Int = 0, size: Int = 3",
        ),
        ("src/q/Queue.kt", "queue.submit(Fast())"),
        ("src/q/Queue.kt", "queue.submit(size = 4, job = Fast())"),
        ("src/p/QueueUse.java", "queue.submit(new Slow(), 0, 5)"),
        ("src/p/QueueUse.java", "queue.submit(new Slow())"),
        // Method and callable references.
        ("src/p/Job.java", "return Job::title;"),
        ("src/q/Queue.kt", "jobs.map(Job::title)"),
        ("src/q/Queue.kt", "= fast::title"),
        ("src/q/Queue.kt", "override fun title(): String"),
    ];
    for (path, text) in expected {
        let source = scenario.read(path);
        assert!(source.contains(text), "{path} lacks {text}:\n{source}");
    }
    assert_eq!(scenario.error_count(), 0);
    let after = compilers.as_ref().map(|c| scenario.compile_and_run(c));
    assert_eq!(after, before);
}

/// REQ-1416: `vlie eval` answers and writes what the MCP call does.
#[test]
fn the_command_line_commits_the_same_change() {
    let over_mcp = Scenario::new();
    over_mcp.commit(CHANGE);
    let on_command_line = Scenario::new();
    let arguments = [
        "eval",
        "--mode",
        "commit",
        "--verify",
        "no_new_errors",
        "--allow-dirty",
        "--no-sync",
        CHANGE,
    ];
    let output = run(
        on_command_line.config.path(),
        on_command_line.root.path(),
        &arguments,
    );
    assert!(output.status.success(), "{output:?}");
    let sources = |scenario: &Scenario| -> Vec<Vec<u8>> {
        let mut files = scenario.files();
        files.retain(|path, _| path.starts_with(scenario.root.path().join("src")));
        files.into_values().collect()
    };
    assert_eq!(sources(&on_command_line), sources(&over_mcp));
}

/// REQ-1416: references hold the old shape, so an overload keeps it for them.
/// Kotlin names no argument of a Java method, and the overload is one, so a
/// named call of the override would lose its names: that change is undone.
#[test]
fn a_delegating_overload_keeps_callable_references_valid() {
    let scenario = Scenario::new();
    let change = "tx.change_signature('p.Job#run', \
         parameters=['#0', '#1', 'boolean urgent = false'], keep_delegating_overload=True)";
    let answer = scenario.commit(change);
    assert_eq!(answer["tx"]["status"], "rolled_back", "{answer}");
    assert!(
        answer.to_string().contains("K11006")
            && answer
                .to_string()
                .contains("Named arguments are not allowed"),
        "{answer}"
    );
    assert_eq!(scenario.read("src/p/Job.java"), JOB);

    let positional = QUEUE.replace("name = \"named\", size = 2", "2, \"named\"");
    write(scenario.root.path(), "src/q/Queue.kt", &positional);
    let reference =
        "package q\n\nimport p.Job\n\nval reference: (Job, Int, String) -> Int = Job::run\n";
    write(scenario.root.path(), "src/q/Reference.kt", reference);
    let answer = scenario.commit(change);
    assert_eq!(answer["tx"]["status"], "committed", "{answer}");
    assert_eq!(scenario.read("src/q/Reference.kt"), reference);
    let job = scenario.read("src/p/Job.java");
    assert!(job.contains("run(int size, String name, boolean urgent)"));
    assert!(job.contains("return run(size, name, false);"), "{job}");
    assert_eq!(scenario.error_count(), 0);
}

/// REQ-1417: a new error, a refusal and a conflict each end the call before
/// the first write.
#[test]
fn a_change_that_cannot_be_completed_leaves_every_file_untouched() {
    let scenario = Scenario::new();
    write(
        scenario.root.path(),
        "src/q/Reference.kt",
        "package q\n\nimport p.Slow\n\nval reference: (Slow, Int, String) -> Int = Slow::run\n",
    );
    let before = scenario.files();
    let rename = "tx.change_signature('p.Job#label', name='title')\n";
    for (script, status, reason) in [
        (
            // The new file still calls the old name.
            format!(
                "{rename}tx.create_file('src/q/Late.kt', \
                 'package q\\n\\nfun late(): String = p.Job().label()\\n')"
            ),
            "rolled_back",
            "Late.kt",
        ),
        (CHANGE.to_owned(), "refused", "callable reference"),
        (
            format!("{rename}tx.change_signature('p.Job#label', name='caption')"),
            "refused",
            "overlap",
        ),
        (
            format!("{rename}tx.change_signature('p.Job#absent', name='caption')"),
            "refused",
            "exactly one declaration",
        ),
    ] {
        let answer = scenario.commit(&script);
        assert_eq!(answer["ok"], false, "{script}: {answer}");
        assert_eq!(answer["tx"]["status"], status, "{script}: {answer}");
        assert!(answer.to_string().contains(reason), "{script}: {answer}");
        assert!(scenario.files() == before, "{script} wrote a file");
    }
}
