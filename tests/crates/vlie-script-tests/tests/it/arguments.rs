// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A script's argument declaration and the values an invocation gives it.

use serde_json::json;
use vlie_extension_starlark::Stability;
use vlie_extension_starlark::args::{ArgDecl, ArgSchema, ArgType};
use vlie_script::{Limits, Script, ScriptError};

use crate::support::{run_with, text, workspace};

const DECLARED: &str = "
ARGS = {
    'name': arg.string(doc = 'A name.'),
    'count': arg.int(doc = 'A count.', default = 2),
    'mode': arg.enum(['fast', 'slow'], doc = 'A mode.', default = 'slow'),
    'deep': arg.bool(doc = 'A flag.', default = False),
    'tags': arg.list(doc = 'Tags.', default = []),
}

def main(args):
    print('ran')
    return [args.name, args.count, args.mode, args.deep, args.tags]
";

fn run(source: &str, args: &[(&str, &str)]) -> vlie_script::RunOutput {
    let db = workspace(&[
        ("A.java", "class A { void f() {} void f(int n) {} }"),
        ("B.kt", "fun g() = 1"),
    ]);
    run_with(
        &db,
        &Script::text("inline", source),
        args,
        Limits::default(),
    )
}

#[test]
fn an_inline_declaration_types_and_defaults_the_values() {
    assert_eq!(
        text(run(DECLARED, &[("name", "x")])).as_deref(),
        Ok(r#"["x",2,"slow",false,[]]"#)
    );
    assert_eq!(
        text(run(
            DECLARED,
            &[
                ("tags", "a"),
                ("name", "x"),
                ("deep", "true"),
                ("tags", "b"),
                ("count", "7")
            ]
        ))
        .as_deref(),
        Ok(r#"["x",7,"slow",true,["a","b"]]"#)
    );
}

/// A mismatch ends the run before `main` starts (REQ-0789).
#[test]
fn a_mismatched_invocation_never_runs_the_script() {
    for args in [
        &[][..],
        &[("name", "x"), ("count", "many")],
        &[("name", "x"), ("mode", "medium")],
        &[("name", "x"), ("other", "1")],
    ] {
        let output = run(DECLARED, args);
        assert!(
            matches!(output.result, Err(ScriptError::Args(_))),
            "{args:?}: {:?}",
            output.result
        );
        assert_eq!(output.log, "", "{args:?}");
    }
    // A script that declares nothing takes nothing.
    let output = run("print('ran')\n1", &[("name", "x")]);
    assert!(matches!(output.result, Err(ScriptError::Args(_))));
    assert_eq!(output.log, "");
}

/// The declaration alone is evaluated before the check, so a top level with
/// an effect shows that nothing else ran (REQ-0789).
#[test]
fn a_refused_invocation_runs_none_of_the_top_level() {
    let declares = "print('top')
n = workspace.files().total
ARGS = {
    'a': arg.int(doc = 'A.'),
}
def main(args): return (n, args.a)";
    let refused = run(declares, &[("a", "x")]);
    assert!(matches!(refused.result, Err(ScriptError::Args(_))));
    assert_eq!(refused.log, "");
    let ran = run(declares, &[("a", "7")]);
    assert_eq!(ran.log, "top\n");
    assert_eq!(text(ran).as_deref(), Ok("[2,7]"));

    // The declaration reads neither the workspace nor the script's names.
    for value in [
        "{'a': arg.int(doc = str(workspace))}",
        "{NAME: arg.int(doc = 'A.')}",
    ] {
        let output = run(
            &format!("print('top')\nNAME = 'a'\nARGS = {value}\ndef main(args): return 1"),
            &[("a", "1")],
        );
        assert!(
            matches!(&output.result, Err(ScriptError::Declaration(_))),
            "{value}: {:?}",
            output.result
        );
        assert_eq!(output.log, "");
    }
}

/// Two declarations, or one under a condition, leave open which the caller
/// has to match, so neither runs.
#[test]
fn a_second_declaration_is_refused_before_the_script_runs() {
    let main = "def main(args): return 1";
    for bindings in [
        "ARGS = {}\nARGS = {}",
        "ARGS = {}\nARGS |= {}",
        "ARGS = {}\ndef ARGS(): pass",
        "x, ARGS = 1, {}",
        "[ARGS] = [{}]",
    ] {
        let output = run(&format!("print('top')\n{bindings}\n{main}"), &[]);
        assert!(
            matches!(output.result, Err(ScriptError::Declaration(_))),
            "{bindings}: {:?}",
            output.result
        );
        assert_eq!(output.log, "", "{bindings}");
    }
    // A name that only starts the same, text and a local declare nothing.
    for bindings in [
        "ARGS_ = 1",
        "s = '''\nARGS = 1\n'''",
        "def f():\n    ARGS = 1",
        "ARGS['a'] = 1 if False else 2",
    ] {
        let output = run(&format!("{bindings}\n1"), &[]);
        assert!(
            !matches!(output.result, Err(ScriptError::Declaration(_))),
            "{bindings}: {:?}",
            output.result
        );
    }
}

#[test]
fn a_declaration_the_host_cannot_read_is_refused() {
    for source in [
        "ARGS = 1\ndef main(args): return 1",
        "ARGS = {'a': 1}\ndef main(args): return 1",
        "ARGS = {'Bad Name': arg.int(doc = 'A.')}\ndef main(args): return 1",
        "ARGS = {'a': arg.int(doc = 'A.', default = 'x')}\ndef main(args): return 1",
    ] {
        let result = run(source, &[]).result;
        assert!(
            matches!(result, Err(ScriptError::Declaration(_))),
            "{source}: {result:?}"
        );
    }
    let no_main = run("print('top')\nARGS = {}\n1", &[]);
    assert!(
        matches!(no_main.result, Err(ScriptError::Load(_))),
        "{:?}",
        no_main.result
    );
    assert_eq!(no_main.log, "");
}

#[test]
fn a_target_argument_arrives_as_the_one_declaration_it_selects() {
    let source =
        "ARGS = {'at': arg.target(doc = 'A declaration.')}\ndef main(args): return args.at.kind";
    assert_eq!(
        text(run(source, &[("at", "g")])).as_deref(),
        Ok("\"function\"")
    );
    assert_eq!(
        text(run(source, &[("at", "B.kt:1:5")])).as_deref(),
        Ok("\"function\"")
    );
    for (target, reason) in [
        ("nope", "selects no declaration"),
        ("A#f", "selects 2 declarations"),
    ] {
        let result = run(source, &[("at", target)]).result;
        assert!(
            matches!(&result, Err(ScriptError::Target { name, reason: why }) if name == "at" && why.contains(reason)),
            "{result:?}"
        );
    }
}

#[test]
fn a_manifest_declares_a_packaged_scripts_arguments_and_calls() {
    let db = workspace(&[("B.kt", "fun g() = 1")]);
    let default = json!(3);
    let count = ArgDecl::new("count", ArgType::Int, Some(&default), "A count.").unwrap();
    let packaged = |source: &str, stability| {
        let schema = ArgSchema::new(vec![count.clone()]);
        let script = Script::packaged("p", source.into(), schema, stability);
        text(run_with(&db, &script, &[], Limits::default()))
    };
    let main = "def main(args): return args.count";
    assert_eq!(packaged(main, Stability::Stable).as_deref(), Ok("3"));
    assert!(matches!(
        packaged("1", Stability::Stable),
        Err(ScriptError::Load(_))
    ));
    let schema = ArgSchema::new(vec![count.clone()]);
    let twice = format!("print('top')\nARGS = {{}}\n{main}");
    let twice = Script::packaged("p", twice.into(), schema, Stability::Stable);
    let refused = run_with(&db, &twice, &[], Limits::default());
    assert!(matches!(refused.result, Err(ScriptError::Declaration(_))));
    assert_eq!(refused.log, "");
    // Only a range that admits the 0.x version admits its experiments.
    let rename =
        "def main(args): return len(rename_preview(workspace.find('g').items[0], 'h').edits)";
    assert!(matches!(
        packaged(rename, Stability::Stable),
        Err(ScriptError::Raised(text)) if text.contains("`rename_preview` is experimental")
    ));
    assert_eq!(
        packaged(rename, Stability::Experimental).as_deref(),
        Ok("1")
    );
}
