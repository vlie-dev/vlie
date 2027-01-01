// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `api`, explored as a script explores it.

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::Value;
use vlie_core::FileId;
use vlie_extension_starlark::args::{ArgDecl, ArgSchema, ArgType};
use vlie_salsa::{Db as _, TestDb, VlieDatabase};
use vlie_script::{
    Analysis, Arguments, CodeActionMode, Limits, PackagedScriptInfo, PackagedScripts, Script,
    ScriptError, Snapshot, TransactionHostError, packaged_scripts,
};

use crate::support::{ROOT, invocation, text, workspace};

const SHAPE: &str = "\
package p;

import java.util.List;

public class Shape<T> {
    private int sides;
    public Shape() {}
    @Deprecated public int area(int side) { return side * sides; }
    public int twice() { int sum = area(2); return sum + area(3); }
    public static class Corner {}
    public record Point(int x, int y) {}
    enum Color { RED }
}

class Square extends Shape<String> {
    @Override public int area(int side) { return 1; }
}

class Bag<T extends Number & Comparable<T>> {
    int[] many;
    List<? extends Number> some;
    T both;
}
";

const USE: &str = "\
package q

class Holder { var size: Int = 0 }

typealias Side = Int

@Deprecated(\"alias\") actual typealias Sides<T> = List<T>

fun caller(): Int = p.Shape<String>().area(1)

val block: (suspend String.(Int) -> Unit)? = null
";

/// Declarations with what the other two files don't write.
const RICH: &str = "\
package r;

import p.Shape;
import r.Mark;

@Mark(\"rich\")
public final class Rich<T extends Number> extends Shape<String> implements Runnable {
    @Mark(\"count\") private static final int count = 0;
    @Mark(\"new\") public <U> Rich(@Mark(\"first\") U first) throws Exception {}
    @Mark(\"go\") public static synchronized <U> void go(U item) throws Exception {}
    @Override public void run() {}
    public static class Inner {}
    enum Kind { @Mark(\"one\") ONE }
    record Pair(int a, int b) {}
}
";

const MARK: &str = "\
package r;

public @interface Mark {
    String value();
}
";

const EXTENDED: &str = "\
package s

@Deprecated(\"old\") internal var Int.doubled: Int
    get() = this * 2
    set(value) {}

@Deprecated(\"old\") internal suspend fun <T : Number> String.extend(by: T): Int = 1

const val MAX = 1

class Member {
    public fun <T> String.ext(by: T): Int = 1
}
";

const PARTIAL: &str = "\
package t;

class Partial {
    void f() { Shap }
}
";

/// A receiver Kotlin offers postfix templates after, which insert other text
/// than their label.
const POSTFIX: &str = "\
fun g(flag: Boolean) {
    flag.
}
";

/// A diagnostic of each file: a Java one with every field, a Kotlin one with
/// only those every diagnostic has.
struct Full;

impl Analysis for Full {
    fn transaction_code_action(
        &self,
        db: &VlieDatabase,
        id: &str,
    ) -> Result<vlie_ide_edit::transaction::RefactoringTransaction, TransactionHostError> {
        if id != "fix-it" {
            return Err(TransactionHostError::FixNotFound(id.to_owned()));
        }
        let file = db
            .workspace()
            .and_then(|workspace| workspace.files(db).first())
            .copied()
            .expect("test workspace has a source file");
        let mut tx = vlie_ide_edit::transaction::RefactoringTransaction::new("Fix it");
        tx.insert(db, file, 0.into(), "// fix\n")
            .map_err(|error| TransactionHostError::Host(Box::new(error)))?;
        Ok(tx)
    }

    fn diagnostics(
        &self,
        db: &VlieDatabase,
        files: &[FileId],
        fixes: CodeActionMode,
    ) -> Option<Vec<Value>> {
        let record = |&file: &FileId| {
            let path = db.lookup_file(file)?.path(db).strip_prefix("/w/")?;
            let at = serde_json::json!({"start": {"line": 0, "character": 0},
                                        "end": {"line": 0, "character": 5}});
            let fixes = match fixes {
                CodeActionMode::Omit => serde_json::json!([]),
                CodeActionMode::Include => {
                    serde_json::json!([{"id": "fix-it", "title": "Fix it", "edit": {}}])
                }
            };
            let mut found = serde_json::json!({
                "file": path, "range": at, "severity": "error", "code": "J1",
                "message": "wrong", "codeActions": fixes,
            });
            if path.ends_with(".java") {
                let more = serde_json::json!({
                    "tags": ["deprecated"], "rule": "removal",
                    "relatedInformation": [{"file": path, "range": at, "message": "here"}],
                    "reportedAt": at["start"], "module": "app",
                });
                for (key, value) in more.as_object()? {
                    found[key] = value.clone();
                }
            }
            Some(found)
        };
        Some(files.iter().filter_map(record).collect())
    }

    fn staged_snapshot(
        &self,
        base: &VlieDatabase,
        changes: &[vlie_script::StagedChange],
        cancellation: Arc<vlie_salsa::CallCancellation>,
    ) -> Result<vlie_script::StagedSnapshot, vlie_script::OverlayError> {
        crate::support::test_staged_snapshot(base, changes, cancellation)
    }
}

fn fixture() -> TestDb {
    workspace(&[
        ("src/p/Shape.java", SHAPE),
        ("src/q/Use.kt", USE),
        ("src/r/Mark.java", MARK),
        ("src/r/Rich.java", RICH),
        ("src/s/Extended.kt", EXTENDED),
        ("src/t/Partial.java", PARTIAL),
        ("src/t/Postfix.kt", POSTFIX),
    ])
}

fn scripts() -> PackagedScripts {
    let default = serde_json::json!("**");
    let glob = ArgDecl::new("glob", ArgType::String, Some(&default), "Which files.");
    let glob = glob.expect("a valid argument");
    packaged_scripts(move || {
        vec![PackagedScriptInfo {
            name: "count-files".into(),
            description: "Counts the files.".to_owned(),
            args: ArgSchema::new(vec![glob]),
        }]
    })
}

fn run(db: &TestDb, source: &str) -> Result<String, ScriptError> {
    let script = Script::text("inline", source);
    let script = if source
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .any(|word| word == "tx")
    {
        script.with_evaluation(
            vlie_runtime::evaluation::EvalMode::DryRun,
            vlie_runtime::evaluation::Verify::ParseOk,
        )
    } else {
        script
    };
    let output = vlie_script::run(
        invocation(&script, Limits::default()),
        &AtomicBool::new(false),
        &mut || Snapshot {
            db: (**db).clone(),
            root: ROOT.into(),
            analysis: Arc::new(Full),
            scripts: scripts(),
        },
    );
    text(output)
}

fn answer(db: &TestDb, source: &str) -> Value {
    let text = run(db, source).unwrap_or_else(|e| panic!("{source}\n{e}"));
    serde_json::from_str(&text).expect("a result is JSON")
}

fn quoted(name: &str) -> String {
    Value::from(name).to_string()
}

/// `api(name)` and the characters it renders to.
fn entry(db: &TestDb, name: &str) -> (Value, usize) {
    let source = format!("api({})", quoted(name));
    let text = run(db, &source).unwrap_or_else(|e| panic!("{source}\n{e}"));
    (
        serde_json::from_str(&text).expect("JSON"),
        text.chars().count(),
    )
}

/// The type names a type expression writes.
fn names(expression: &str) -> impl Iterator<Item = &str> {
    let separators = |c: char| !c.is_alphanumeric() && c != '_';
    expression.split(separators).filter(|name| !name.is_empty())
}

fn strings(value: &Value) -> Vec<&str> {
    let items = value.as_array().into_iter().flatten();
    items.filter_map(Value::as_str).collect()
}

fn keys(value: &Value) -> Vec<&str> {
    let entries = value.as_object().into_iter().flatten();
    entries.map(|(key, _)| key.as_str()).collect()
}

/// Every name reached from `api()` by following the names it returns, types
/// and members, each entry checked against its bound.
fn explore(db: &TestDb) -> Vec<(String, Value)> {
    let top = run(db, "api()").expect("the overview");
    assert!(top.chars().count() <= 2_000, "{}", top.chars().count());
    let top: Value = serde_json::from_str(&top).expect("JSON");
    let areas: BTreeSet<&str> = keys(&top["areas"]).into_iter().collect();
    for part in ["areas", "types"] {
        for (name, doc) in top[part].as_object().expect("names and lines") {
            let doc = doc.as_str().unwrap_or_default();
            assert!(!doc.is_empty() && !doc.contains('\n'), "{name}: {doc:?}");
        }
    }
    let mut seen = BTreeSet::new();
    let mut queue: VecDeque<String> = areas
        .iter()
        .copied()
        .chain(keys(&top["types"]))
        .map(str::to_owned)
        .collect();
    let mut entries = Vec::new();
    while let Some(name) = queue.pop_front() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let (found, chars) = entry(db, &name);
        let bound = if areas.contains(name.as_str()) {
            6_000
        } else {
            3_000
        };
        assert!(chars <= bound, "api(\"{name}\") is {chars} characters");
        let mut types: Vec<&str> = Vec::new();
        types.extend(found["base"].as_str());
        types.extend(strings(&found["kinds"]));
        types.extend(found["returns"].as_str());
        types.extend(found["type"].as_str());
        let params = found["params"].as_array().into_iter().flatten();
        types.extend(params.filter_map(|param| param["type"].as_str()));
        types.extend(found["value"].as_str());
        let fields = found["fields"].as_object().into_iter().flatten();
        types.extend(fields.filter_map(|(_, ty)| ty.as_str()));
        for (argument, line) in found["args"].as_object().into_iter().flatten() {
            queue.push_back(format!("{name}.{argument}"));
            types.extend(line["value"].as_str());
            // A type of `arg` is a member of an area, so it is one name.
            queue.extend(line["type"].as_str().map(str::to_owned));
        }
        let (of_arg, types): (Vec<&str>, Vec<&str>) =
            types.into_iter().partition(|ty| ty.starts_with("arg."));
        queue.extend(of_arg.into_iter().map(str::to_owned));
        queue.extend(types.into_iter().flat_map(names).map(str::to_owned));
        for member in keys(&found["fields"])
            .into_iter()
            .chain(keys(&found["methods"]))
        {
            queue.push_back(format!("{name}.{member}"));
        }
        queue.extend(keys(&found["members"]).into_iter().map(str::to_owned));
        entries.push((name, found));
    }
    entries
}

#[test]
fn api_reaches_every_binding_and_type_within_its_bounds() {
    let db = fixture();
    let entries = explore(&db);
    let reached: BTreeSet<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();

    // Every declared type, as the published reference lists them.
    let reference = vlie_script_api::reference();
    let declared = reference
        .lines()
        .filter_map(|line| line.strip_prefix("## `")?.strip_suffix('`'));
    for ty in declared {
        assert!(reached.contains(ty), "{ty}");
    }
    for name in [
        "scripts.count-files",
        "scripts.count-files.glob",
        "arg.string",
    ] {
        assert!(reached.contains(name), "{name}");
    }

    // Every attribute and call a value really has.
    for (_, found) in &entries {
        let (Some(name), Some(example)) = (found["name"].as_str(), found["example"].as_str())
        else {
            continue;
        };
        if found["signature"].is_string() || found["type"].is_string() {
            continue;
        }
        let members = answer(&db, &format!("x = {example}\ndir(x)"));
        let owner = answer(&db, &format!("x = {example}\napi(x)[\"name\"]"));
        let owner = owner.as_str().expect("a type name");
        let owner = owner.split('[').next().unwrap_or(owner);
        assert!(
            owner == name || name == "Declaration",
            "{example} is a {owner}, not a {name}"
        );
        for member in strings(&members) {
            let member = format!("{owner}.{member}");
            assert!(reached.contains(member.as_str()), "{member}");
        }
        // An object lists all its kind has, so none is declared in excess.
        if found["methods"].is_object() || found["base"].is_string() {
            let members: BTreeSet<&str> = strings(&members).into_iter().collect();
            let listed: BTreeSet<&str> = keys(&found["fields"])
                .into_iter()
                .chain(keys(&found["methods"]))
                .collect();
            if found["base"].is_string() {
                let extra: Vec<_> = members.difference(&listed).collect();
                assert!(extra.is_empty(), "{name}: {extra:?}");
                for field in keys(&found["fields"]) {
                    assert!(members.contains(field), "{name}.{field}");
                }
            }
        }
    }
}

/// Whether a value whose types are `found` is what `expected` writes. A list
/// gives the type of each item. `None` and an empty list show nothing of a
/// type that could be something else, so neither conforms to one.
fn conforms(expected: &str, found: &Value) -> bool {
    expected
        .split('|')
        .map(str::trim)
        .filter(|one| *one != "None" || expected == "None")
        .any(|one| {
            if let Some(element) = one.strip_prefix("list[").and_then(|t| t.strip_suffix(']')) {
                return found.as_array().is_some_and(|items| {
                    !items.is_empty() && items.iter().all(|item| conforms(element, item))
                });
            }
            let Some(found) = found.as_str() else {
                return false;
            };
            if let Some(element) = one.strip_prefix("Page[").and_then(|t| t.strip_suffix(']')) {
                let items = found
                    .strip_prefix("Page[")
                    .and_then(|t| t.strip_suffix(']'));
                return items.is_some_and(|items| {
                    items
                        .split('|')
                        .all(|item| conforms(element, &item.trim().into()))
                });
            }
            // `Page` itself is the type of a page of anything.
            one == "Page" && found.starts_with("Page[")
                || found == one
                || one == "any"
                || one == "Declaration" && found.ends_with("Decl")
        })
}

/// The type of a value, or of each item of a list.
const TYPE_OF: &str = "\
def one(v):
    if v == None:
        return \"None\"
    if type(v) == \"string\":
        return \"str\"
    return api(v)[\"name\"]

def of(v):
    if type(v) == \"list\":
        return [one(e) for e in v]
    return one(v)
";

fn type_of(db: &TestDb, expression: &str) -> Value {
    answer(db, &format!("{TYPE_OF}\nof({expression})"))
}

#[test]
fn every_example_runs_and_gives_its_declared_type() {
    let db = fixture();
    let mut wrong = Vec::new();
    for (name, found) in explore(&db) {
        let Some(example) = found["example"].as_str() else {
            continue;
        };
        let expected = found["returns"]
            .as_str()
            .or_else(|| found["type"].as_str())
            .or_else(|| found["name"].as_str())
            .expect("a type");
        if let Err(error) = run(&db, &format!("x = {example}\n1")) {
            wrong.push(format!("{name}: {example} fails: {error}"));
            continue;
        }
        let observed = type_of(&db, example);
        if !conforms(expected, &observed) {
            wrong.push(format!(
                "{name}: {example} gives {observed}, not {expected}"
            ));
        }
        // A page's items are a list of the element's type.
        let element = expected
            .strip_prefix("Page[")
            .and_then(|t| t.strip_suffix(']'));
        if let Some(element) = element {
            let items = type_of(&db, &format!("{example}.items"));
            if !conforms(&format!("list[{element}]"), &items) {
                wrong.push(format!("{name}: {example}.items gives {items}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A field some values lack is absent from one of these.
const ABSENT: &[(&str, &str)] = &[
    (
        "Diagnostic.tags",
        "workspace.file(\"src/q/Use.kt\").diagnostics()[0]",
    ),
    (
        "Diagnostic.relatedInformation",
        "workspace.file(\"src/q/Use.kt\").diagnostics()[0]",
    ),
    (
        "Diagnostic.rule",
        "workspace.file(\"src/q/Use.kt\").diagnostics()[0]",
    ),
    (
        "Diagnostic.reportedAt",
        "workspace.file(\"src/q/Use.kt\").diagnostics()[0]",
    ),
    (
        "Diagnostic.module",
        "workspace.file(\"src/q/Use.kt\").diagnostics()[0]",
    ),
    (
        "TypeRef.name",
        "workspace.find(\"p.Bag#many\").items[0].type",
    ),
    (
        "TypeRef.args",
        "workspace.find(\"p.Bag#many\").items[0].type",
    ),
    (
        "TypeRef.nullable",
        "workspace.find(\"p.Bag\").items[0].type_params[0].bounds[0]",
    ),
    (
        "TypeRef.element",
        "workspace.find(\"p.Shape#area\").items[0].type",
    ),
    (
        "TypeRef.bound",
        "workspace.find(\"p.Shape#area\").items[0].type",
    ),
    (
        "TypeRef.type",
        "workspace.find(\"p.Shape#area\").items[0].type",
    ),
    (
        "TypeRef.types",
        "workspace.find(\"p.Shape#area\").items[0].type",
    ),
    (
        "TypeRef.receiver",
        "workspace.find(\"p.Shape#area\").items[0].type",
    ),
    (
        "TypeRef.params",
        "workspace.find(\"p.Shape#area\").items[0].type",
    ),
    (
        "TypeRef.ret",
        "workspace.find(\"p.Shape#area\").items[0].type",
    ),
    (
        "TypeRef.suspend",
        "workspace.find(\"p.Shape#area\").items[0].type",
    ),
    (
        "TypeRef.function_kind",
        "workspace.find(\"p.Shape#area\").items[0].type",
    ),
];

#[test]
fn a_field_that_is_not_always_there_is_absent_where_it_says() {
    let db = fixture();
    let mut optional = Vec::new();
    for (name, found) in explore(&db) {
        if found["always"] == false {
            optional.push(name);
        }
    }
    for name in &optional {
        let (_, field) = name.rsplit_once('.').expect("a field's name");
        let (_, value) = ABSENT
            .iter()
            .find(|(known, _)| known == name)
            .unwrap_or_else(|| panic!("no value is known to lack {name}"));
        let lacks = format!("hasattr({value}, {})", quoted(field));
        assert_eq!(answer(&db, &lacks), false, "{name}: {value}");
    }
    let listed: BTreeSet<&str> = ABSENT.iter().map(|(name, _)| *name).collect();
    let optional: BTreeSet<&str> = optional.iter().map(String::as_str).collect();
    assert_eq!(listed, optional);
}

/// Every value the fixture's declarations, outlines and diagnostics lead to
/// has a declared type that lists each of its attributes.
#[test]
fn no_value_has_an_attribute_its_type_does_not_declare() {
    let db = fixture();
    let found = answer(
        &db,
        r#"
def main(args):
    frontier = [workspace.diagnostics().items, workspace.files().items]
    for file in workspace.files().items:
        frontier.append(file.declarations())
        frontier.append(file.outline())
        frontier.append(file.diagnostics())
    seen = {}
    undeclared = []
    for _ in range(4):
        following = []
        for values in frontier:
            for value in values:
                kind = type(value)
                if kind == "list":
                    following.append(value)
                    continue
                if kind in ("string", "int", "bool", "NoneType", "dict"):
                    continue
                name = api(value)["name"].split("[")[0]
                entry = api(name)
                declared = list(entry.get("fields", {})) + list(entry.get("methods", {}))
                for member in dir(value):
                    if member not in declared:
                        undeclared.append(name + "." + member)
                seen[name] = True
                following.append([getattr(value, f) for f in entry.get("fields", {}) if hasattr(value, f)])
        frontier = following
    return {"seen": sorted(seen), "undeclared": undeclared}
"#,
    );
    assert_eq!(found["undeclared"], serde_json::json!([]), "{found}");
    for name in [
        "ClassDecl",
        "MethodDecl",
        "ParamDecl",
        "TypeAliasDecl",
        "TypeRef",
        "Location",
    ] {
        assert!(strings(&found["seen"]).contains(&name), "{name}: {found}");
    }
}

#[test]
fn a_signature_shows_how_each_parameter_is_given() {
    let db = fixture();
    for (name, expected) in [
        (
            "api",
            "api(name: any = ..., /, *, search: str = ...) -> dict",
        ),
        (
            "ws.files",
            "files(glob: str = \"**\", *, limit: int = 1000) -> Page[file]",
        ),
        ("ws.file", "file(path: str, /) -> file | None"),
    ] {
        let (found, _) = entry(&db, name);
        assert_eq!(found["signature"], expected, "{name}");
    }
}

/// The parameters the host unpacks itself take what they declare and refuse
/// other values, as the binding can't say.
#[test]
fn a_parameter_takes_its_declared_type() {
    let db = fixture();
    let file = "workspace.file('src/p/Shape.java')";
    let found = format!("{file}.diagnostics()[0]");
    for call in ["node_at", "type_at", "resolve", "completions"] {
        for taken in [
            "(8, 52)",
            "workspace.find('p.Shape#area').items[0].location",
        ] {
            run(&db, &format!("x = {file}.{call}({taken})\n1"))
                .unwrap_or_else(|e| panic!("{call}({taken}): {e}"));
        }
        for refused in ["1", "'8:5'", "None"] {
            run(&db, &format!("{file}.{call}({refused})")).expect_err(refused);
        }
    }
    run(&db, &format!("{file}.code_actions({found})")).expect("a diagnostic");
    run(&db, &format!("{file}.code_actions(1)")).expect_err("no diagnostic");
    for (name, default) in [
        ("string", "'a'"),
        ("int", "1"),
        ("bool", "True"),
        ("list", "['a']"),
        ("path", "'src'"),
        ("target", "'p.Shape'"),
    ] {
        let declare = |default: &str| {
            format!(
                "ARGS = {{'a': arg.{name}(doc = 'A.', default = {default})}}\ndef main(args):\n    return 1"
            )
        };
        run(&db, &declare(default)).unwrap_or_else(|e| panic!("{name}: {e}"));
        run(&db, &declare("1.5")).expect_err(name);
    }
}

#[test]
fn a_value_answers_for_its_own_type() {
    let db = fixture();
    let of = |value: &str| {
        answer(&db, &format!("api({value})[\"name\"]"))
            .as_str()
            .expect("a name")
            .to_owned()
    };
    for (value, expected) in [
        ("ws", "workspace"),
        ("workspace", "workspace"),
        ("workspace.find('p.Shape#area').items[0]", "MethodDecl"),
        ("arg", "arg"),
        ("None", "None"),
        ("1", "int"),
        ("[]", "list"),
        ("(1,)", "tuple"),
        ("[1, None]", "list[int | None]"),
        ("workspace.files().items", "list[file]"),
        ("workspace.find('p.Shape#area')", "Page[MethodDecl]"),
    ] {
        assert_eq!(of(value), expected, "{value}");
    }
    assert_eq!(answer(&db, "api('str')[\"name\"]"), "str");
    assert_eq!(
        answer(&db, "api(workspace.files().items)[\"items\"]"),
        "file"
    );
    assert_eq!(answer(&db, "api(api)[\"name\"]"), "api");
    assert_eq!(answer(&db, "api('ws.find')[\"name\"]"), "workspace.find");
    assert_eq!(
        answer(&db, "api('list[MethodDecl] | None')[\"name\"]"),
        "MethodDecl"
    );
    assert_eq!(
        answer(&db, "api('Page[Call]')[\"fields\"][\"items\"]"),
        "list[Call]"
    );
    let found = answer(&db, "api(search = 'CALLERS')[\"members\"]");
    assert!(keys(&found).contains(&"Declaration.callers"), "{found}");
    let found = answer(&db, "api(search = 'counts the')[\"members\"]");
    assert_eq!(keys(&found).first(), Some(&"scripts.count-files"));
    let script = answer(&db, "api('scripts.count-files')");
    assert_eq!(script["args"]["glob"]["type"], "arg.string");
    assert_eq!(script["args"]["glob"]["value"], "str");
    assert_eq!(script["args"]["glob"]["default"], "\"**\"");
}

#[test]
fn an_error_names_the_closest_member_and_the_call_that_explains_it() {
    let db = fixture();
    let area = "workspace.find('p.Shape#area').items[0]";
    for (source, expected) in [
        ("api('ws.fnd')", "api(\"workspace.find\")".to_owned()),
        ("api('MethodDcl')", "api(\"MethodDecl\")".to_owned()),
        (
            "api('scripts.count')",
            "api(\"scripts.count-files\")".to_owned(),
        ),
        ("api('nothing')", "see api()".to_owned()),
        ("workspace.finds('A')", "api(\"workspace.find\")".to_owned()),
        (
            "workspace.find(1)",
            "see api(\"workspace.find\")".to_owned(),
        ),
        (
            "ws.find('A', lim = 1)",
            "see api(\"workspace.find\")".to_owned(),
        ),
        ("workspace.find()", "see api(\"workspace.find\")".to_owned()),
        (
            "rename_preview(1, 'a')",
            "see api(\"rename_preview\")".to_owned(),
        ),
        ("api(search = 1)", "see api(\"api\")".to_owned()),
        (
            "workspace.file('src/p/Shape.java').node_at(1)",
            "see api(\"file.node_at\")".to_owned(),
        ),
        (
            "workspace.find('p.Shape', limit = 0)",
            "api(\"workspace.find\")".to_owned(),
        ),
        (
            &format!("{area}.paramz"),
            "`params`, see api(\"MethodDecl.params\")".to_owned(),
        ),
        (&format!("{area}.location.lin"), "`line`".to_owned()),
        (
            &format!("{area}.callers(limit = 'x')"),
            "see api(\"Declaration.callers\")".to_owned(),
        ),
    ] {
        let error = run(&db, source).expect_err(source).to_string();
        assert!(error.contains(&expected), "{source}: {error}");
    }
}

/// A method name two types have is told apart by the object that refused the
/// call, whatever the source names it.
#[test]
fn an_argument_error_names_the_call_of_the_object_that_refused_it() {
    let db = fixture();
    let file = "f = workspace.file('src/p/Shape.java')\n";
    for (source, expected) in [
        (
            format!("{file}f.diagnostics(limit = 0)"),
            "file.diagnostics",
        ),
        (format!("{file}g = f.diagnostics\ng(1)"), "file.diagnostics"),
        (
            "g = workspace.diagnostics\ng(limit = 0)".to_owned(),
            "workspace.diagnostics",
        ),
        (
            "g = workspace.find\nworkspace.files()\ng(1)".to_owned(),
            "workspace.find",
        ),
        ("arg.int(1)".to_owned(), "arg.int"),
    ] {
        let error = run(&db, &source).expect_err(&source).to_string();
        let expected = format!("see api(\"{expected}\")");
        assert!(error.contains(&expected), "{source}: {error}");
    }
    // A builtin and a method of a string share a name with a call here.
    for source in ["int(1, 2, 3)", "workspace.files()\n'a'.find(1)"] {
        let error = run(&db, source).expect_err(source).to_string();
        assert!(!error.contains("see api("), "{source}: {error}");
    }
}

/// Descriptions that JSON escapes, and more scripts, arguments and values
/// than one entry holds, stay within the bounds and are all reached.
#[test]
fn a_long_packaged_script_is_bounded_and_every_part_of_it_is_reached() {
    let quotes = "\"\\".repeat(300);
    let values: Vec<String> = (0..400).map(|i| format!("\"value\\{i}\"")).collect();
    let args = |quotes: &str, values: &[String]| {
        let ty = ArgType::parse("enum", Some(values.to_vec())).expect("an enum");
        let default = serde_json::json!(values[0]);
        let one = |i: usize| ArgDecl::new(&format!("a{i:03}"), ty.clone(), Some(&default), quotes);
        ArgSchema::new((0..60).map(|i| one(i).expect("valid")).collect())
    };
    let args = args(&quotes, &values);
    let scripts = packaged_scripts(move || {
        (0..120)
            .map(|i| PackagedScriptInfo {
                name: format!("s{i:03}").into(),
                description: quotes.clone(),
                args: args.clone(),
            })
            .collect()
    });
    let ask = |name: &str, bound: usize| -> Value {
        let script = Script::text("inline", format!("api({})", quoted(name)));
        let output = vlie_script::run_without_workspace(
            invocation(&script, Limits::default()),
            &AtomicBool::new(false),
            scripts.clone(),
        );
        let text = text(output.expect("no workspace")).expect(name);
        assert!(
            text.chars().count() <= bound,
            "api({name}) is {}",
            text.chars().count()
        );
        serde_json::from_str(&text).expect("JSON")
    };
    let mut listed = 0;
    let mut next = Some("scripts".to_owned());
    while let Some(name) = next {
        let found = ask(&name, 6_000);
        listed += keys(&found["members"]).len();
        next = found["next"].as_str().map(str::to_owned);
    }
    assert_eq!(listed, 120);
    let script = ask("scripts.s000", 6_000);
    let shown = keys(&script["args"]).len();
    let mut reached = 0;
    let mut next = script["next"].as_str().map(str::to_owned);
    while let Some(name) = next {
        let found = ask(&name, 3_000);
        reached += 1;
        next = found["next"].as_str().map(str::to_owned);
    }
    assert_eq!(shown + reached, 60);
    let mut seen = 0;
    let mut next = Some("scripts.s000.a059".to_owned());
    while let Some(name) = next {
        let found = ask(&name, 3_000);
        seen += strings(&found["values"]).len();
        next = found["more"].as_str().map(str::to_owned);
    }
    assert_eq!(seen, 400);
    let found = Script::text("inline", "api(search = 's0')");
    let output = vlie_script::run_without_workspace(
        invocation(&found, Limits::default()),
        &AtomicBool::new(false),
        scripts.clone(),
    );
    let found = text(output.expect("no workspace")).expect("a search");
    assert!(found.chars().count() <= 6_000);
}

/// The scripts are looked for only when `api` is asked about them.
#[test]
fn api_looks_for_scripts_only_when_asked_about_them() {
    let looked = Arc::new(AtomicBool::new(false));
    for (source, expected) in [
        ("api()", false),
        ("api('ws.find')", false),
        ("api('scripts')", true),
    ] {
        looked.store(false, Ordering::Relaxed);
        let seen = Arc::clone(&looked);
        let scripts = packaged_scripts(move || {
            seen.store(true, Ordering::Relaxed);
            Vec::new()
        });
        let script = Script::text("inline", source);
        let output = vlie_script::run_without_workspace(
            invocation(&script, Limits::default()),
            &AtomicBool::new(false),
            scripts,
        );
        assert!(output.is_some(), "{source}");
        assert_eq!(looked.load(Ordering::Relaxed), expected, "{source}");
    }
}

#[test]
fn api_alone_needs_no_workspace() {
    let never = AtomicBool::new(false);
    let detached = |source: &str| {
        let script = Script::text("inline", source);
        let invocation = invocation(&script, Limits::default());
        vlie_script::run_without_workspace(invocation, &never, scripts()).map(text)
    };
    for source in [
        "api()",
        "api(ws)",
        "api('scripts')",
        "[api(search = 'find'), api(workspace)]",
    ] {
        let answered = detached(source).unwrap_or_else(|| panic!("{source} needs a workspace"));
        assert!(answered.is_ok(), "{source}: {answered:?}");
    }
    for source in [
        "1 + 1",
        "api(workspace.find('A'))",
        "api()\nworkspace.files()",
        "ARGS = {'at': arg.target(default = 'A', doc = 'At.')}\ndef main(args):\n    return api()",
    ] {
        assert!(detached(source).is_none(), "{source}");
    }
}

/// The overview, the reference and the resource come from one source.
#[test]
fn the_resource_holds_what_api_returns() {
    let db = fixture();
    let top = run(&db, "api()").expect("the overview");
    let resource = vlie_script_api::resource_text();
    assert!(resource.contains(&top), "{resource}");
}

/// The published reference is what the declarations say.
#[test]
fn the_published_reference_is_current() {
    expect_test::expect_file!["../../../../../crates/ext/vlie-script-api/reference.md"]
        .assert_eq(&vlie_script_api::reference());
}

/// A call the manifest's range doesn't admit is refused by its declaration.
#[test]
fn a_packaged_script_without_the_range_may_not_call_an_experimental_call() {
    let db = fixture();
    let script = Script::packaged(
        "p",
        "def main(args):\n    return workspace.file('src/q/Use.kt').completions((1, 1))".into(),
        ArgSchema::default(),
        vlie_extension_starlark::Stability::Stable,
    );
    let args = [];
    let mut invocation = invocation(&script, Limits::default());
    invocation.arguments = Arguments::Text(&args);
    let output = vlie_script::run(invocation, &AtomicBool::new(false), &mut || {
        crate::support::snapshot(&db)
    });
    let error = text(output).expect_err("refused").to_string();
    assert!(error.contains("is experimental"), "{error}");
}

#[test]
fn skills_are_available_without_a_workspace() {
    let source = Script::text("inline", "skills(search = 'find callers')");
    let output = vlie_script::run_without_workspace(
        invocation(&source, Limits::default()),
        &AtomicBool::new(false),
        packaged_scripts(Vec::new),
    );
    let result: Value =
        serde_json::from_str(&text(output.expect("no workspace")).unwrap()).unwrap();
    assert_eq!(result[0]["skill"], "vlie-mcp");
    let db = fixture();
    let navigation = answer(&db, "skills()");
    for skill in navigation["skills"].as_array().unwrap() {
        let detail = answer(&db, skill["call"].as_str().unwrap());
        assert_eq!(detail["name"], skill["name"]);
        for entry in detail["sections"]
            .as_array()
            .unwrap()
            .iter()
            .chain(detail["references"].as_array().unwrap())
        {
            let body = answer(&db, entry["call"].as_str().unwrap());
            assert!(body.as_str().is_some_and(|body| !body.trim().is_empty()));
            assert_eq!(body, answer(&db, &format!("skills({})", entry["path"])));
        }
    }
    for hit in result.as_array().unwrap() {
        let body = answer(&db, hit["call"].as_str().unwrap());
        assert_eq!(body, answer(&db, &format!("skills({})", hit["path"])));
    }
    let hits = answer(
        &db,
        r#"
[(hit["score"], skills(hit["path"]), hit["api"]) for hit in skills(search = "find callers")]
"#,
    );
    assert!(hits.as_array().unwrap().iter().any(|hit| {
        hit[2]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("api(\"Declaration.callers\")"))
    }));
    assert!(
        answer(&db, "skills('vlie-cli')['body']")
            .as_str()
            .unwrap()
            .contains("sync")
    );
    assert!(
        answer(
            &db,
            "skills('vlie-cli/references/exit-codes.md#Exit codes')"
        )
        .as_str()
        .unwrap()
        .contains("Meaning")
    );
    let ambiguous = run(&db, "skills('vlie-cli', search = 'sync')").expect_err("ambiguous request");
    assert!(ambiguous.to_string().contains("not both"));
    let unknown = run(&db, "skills('../../workspace/skills/evil')").expect_err("unknown skill");
    assert!(unknown.to_string().contains("see skills()"));
}

#[test]
fn api_handles_nested_unions_case_insensitive_aliases_and_whole_word_offline_check() {
    let db = fixture();
    assert_eq!(answer(&db, "api('list[int | None]')[\"name\"]"), "int");
    assert_eq!(answer(&db, "api('WS')[\"name\"]"), "workspace");
    assert_eq!(
        answer(
            &db,
            "api(struct(path = 'a', line = 1, column = 1, end_line = 1, end_column = 2))[\"name\"]"
        ),
        "Location"
    );
    // A plain struct sharing field names with custom StarlarkValue `Node` must stay `struct`.
    assert_eq!(
        answer(
            &db,
            "api(struct(kind = 'x', text = 'y', range = None, location = None))[\"name\"]"
        ),
        "struct"
    );
    // Substring-only identifiers containing `api`, `skills`, or `tx` must not
    // trigger an offline run without a workspace, while scripts that actually
    // call `api()` alongside such identifiers still succeed offline.
    let never = AtomicBool::new(false);
    for source in ["rapid = 1", "skillset = 1", "ctx_value = 1", "tx_value = 1"] {
        let script = Script::text("inline", source);
        let output = vlie_script::run_without_workspace(
            invocation(&script, Limits::default()),
            &never,
            scripts(),
        );
        assert!(
            output.is_none(),
            "{source} must not run offline without a workspace"
        );
    }
    for source in ["ctx_value = 1\napi()", "tx_value = 1\napi()"] {
        let script = Script::text("inline", source);
        let output = vlie_script::run_without_workspace(
            invocation(&script, Limits::default()),
            &never,
            scripts(),
        );
        assert!(output.is_some(), "{source} should run offline");
        assert!(text(output.unwrap()).is_ok(), "{source}");
    }
}
