// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use serde_json::{Value, json};
use vlie_extension_starlark::args::{ArgDecl, ArgSchema, ArgType};
use vlie_script_api::{
    PackagedScriptInfo,
    describe::{Doc, LIST_CHARS, named, of_value, overview, search},
    packaged_scripts,
};

fn json_doc(doc: &Doc) -> Value {
    serde_json::from_str(&doc.json()).unwrap()
}

#[test]
fn doc_json_preserves_order_escaping_and_value_kinds() {
    let doc = Doc::Map(vec![
        (
            "z\n\"".to_owned(),
            Doc::List(vec![
                Doc::None,
                Doc::Bool(false),
                Doc::Bool(true),
                Doc::Float(-1.25),
            ]),
        ),
        ("a".to_owned(), Doc::Text("\tλ🙂\\".to_owned())),
    ]);
    assert_eq!(
        doc.json(),
        "{\"z\\n\\\"\":[null,false,true,-1.25],\"a\":\"\\tλ🙂\\\\\"}"
    );
    assert_eq!(
        json_doc(&doc),
        json!({"z\n\"":[null,false,true,-1.25],"a":"\tλ🙂\\"})
    );
}

#[test]
fn doc_json_string_codec_round_trips_generated_unicode() {
    for code in (0..=0x10ffff).step_by(997).chain(0..32) {
        let Some(ch) = char::from_u32(code) else {
            continue;
        };
        let text = format!("start{ch}\"\\\n{ch}end");
        let doc = Doc::Map(vec![(text.clone(), Doc::Text(text.clone()))]);
        assert_eq!(json_doc(&doc), json!({(text.clone()):text}));
    }
}

#[test]
fn overview_has_areas_and_value_types_in_separate_maps() {
    let found = json_doc(&overview());
    assert!(
        found["about"]
            .as_str()
            .unwrap()
            .contains(&vlie_extension_abi::SCRIPT_API_VERSION.to_string())
    );
    assert!(found["areas"]["workspace"].is_string());
    assert!(found["areas"]["scripts"].is_string());
    assert!(found["areas"].get("ClassDecl").is_none());
    assert!(found["types"]["ClassDecl"].is_string());
    assert!(found["types"].get("workspace").is_none());
}

#[test]
fn expressions_distinguish_named_and_runtime_list_types() {
    let scripts = packaged_scripts(Vec::new);
    for (expression, expected) in [
        ("None | list[list[None | int]]", "int"),
        ("list[list[MethodDecl | None]]", "MethodDecl"),
        ("None | None", "None"),
        ("  ctx  ", "workspace"),
        ("mEtHoDdEcL", "MethodDecl"),
        ("struct", "struct"),
    ] {
        assert_eq!(
            json_doc(&named(expression, &scripts).unwrap())["name"],
            expected
        );
    }
    let paged = json_doc(&named("Page[MethodDecl]", &scripts).unwrap());
    assert_eq!(paged["name"], "Page[MethodDecl]");
    assert_eq!(
        paged["fields"],
        json!({"items":"list[MethodDecl]","total":"int","truncated":"bool"})
    );
    let value = json_doc(&of_value("list[int | None]", &scripts).unwrap());
    assert_eq!(value["items"], "int | None");
    assert_eq!(value["name"], "list[int | None]");
    assert_eq!(
        json_doc(&of_value("MethodDecl", &scripts).unwrap())["name"],
        "MethodDecl"
    );
    assert!(named("list[", &scripts).is_err());
    assert!(named("list[]", &scripts).is_err());
}

#[test]
fn unknown_names_report_the_correct_level_and_nearest_known_member() {
    let scripts = packaged_scripts(Vec::new);
    let error = |name| named(name, &scripts).unwrap_err();
    assert!(error("ws.fnd").contains("api(\"workspace.find\")"));
    assert!(error("workspace.zzzzzzzzzz").ends_with("see api(\"workspace\")"));
    assert!(error("wokspace.files").contains("api(\"workspace\")"));
    assert!(error("zzzzzzzzzz").ends_with("see api()"));
    assert!(error("scripts.missing").contains("`scripts.missing` names nothing"));
    assert!(error("scripts:no-number").contains("names nothing"));
}

#[test]
fn packaged_script_metadata_is_loaded_once_and_only_when_needed() {
    let calls = Arc::new(AtomicUsize::new(0));
    let captured = calls.clone();
    let scripts = packaged_scripts(move || {
        captured.fetch_add(1, Ordering::SeqCst);
        vec![PackagedScriptInfo {
            name: "unusual-zircon".into(),
            description: "Find zircon.".into(),
            args: ArgSchema::default(),
        }]
    });
    let other = scripts.clone();
    assert!(named("workspace", &scripts).is_ok());
    assert!(named("scriptsX", &scripts).is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    let found = json_doc(&named("scripts", &scripts).unwrap());
    assert_eq!(found["members"]["scripts.unusual-zircon"], "Find zircon.");
    assert!(named("scripts.unusual-zircon", &other).is_ok());
    assert_eq!(
        json_doc(&search("zircon", &other))["members"]["scripts.unusual-zircon"],
        "Find zircon."
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        json_doc(&search("zzzzzzzzzz", &other))["members"],
        json!({})
    );
}

#[test]
fn script_argument_defaults_render_in_starlark_syntax() {
    let entries = [
        ("required", ArgType::String, None, "str", Value::Null),
        (
            "text",
            ArgType::String,
            Some(json!("a\"b")),
            "str",
            json!("\"a\\\"b\""),
        ),
        ("number", ArgType::Int, Some(json!(-5)), "int", json!("-5")),
        (
            "yes",
            ArgType::Bool,
            Some(json!(true)),
            "bool",
            json!("True"),
        ),
        (
            "no",
            ArgType::Bool,
            Some(json!(false)),
            "bool",
            json!("False"),
        ),
        (
            "words",
            ArgType::List,
            Some(json!(["a", "b"])),
            "list[str]",
            json!("[\"a\",\"b\"]"),
        ),
        (
            "path",
            ArgType::Path,
            Some(json!("src/A.java")),
            "str",
            json!("\"src/A.java\""),
        ),
        (
            "target",
            ArgType::Target,
            Some(json!("p.A")),
            "str",
            json!("\"p.A\""),
        ),
        (
            "color",
            ArgType::Enum(vec!["red".into(), "blue".into()].into_boxed_slice()),
            Some(json!("red")),
            "str",
            json!("\"red\""),
        ),
    ];
    let args = ArgSchema::new(
        entries
            .iter()
            .map(|(name, ty, default, _, _)| {
                ArgDecl::new(name, ty.clone(), default.as_ref(), "Argument description.").unwrap()
            })
            .collect(),
    );
    let scripts = packaged_scripts(move || {
        vec![PackagedScriptInfo {
            name: "choices".into(),
            description: "Choices.".into(),
            args,
        }]
    });
    for (name, ty, _, value, default) in entries {
        let entry = json_doc(&named(&format!("scripts.choices.{name}"), &scripts).unwrap());
        assert_eq!(entry["type"], format!("arg.{}", ty.as_str()));
        assert_eq!(entry["value"], value);
        assert_eq!(entry["default"], default);
        if name == "color" {
            assert_eq!(entry["values"], json!(["red", "blue"]));
        } else {
            assert!(entry.get("values").is_none());
        }
    }
    let err = named("scripts.choices.colr", &scripts).unwrap_err();
    assert!(err.contains("scripts.choices.color"));
    assert!(err.ends_with("see api(\"scripts.choices\")"));
}

#[test]
fn pagination_advances_and_retains_all_arguments_and_values() {
    let quotes = "\"".repeat(100);
    let ty = ArgType::Enum(
        (0..60)
            .map(|i| format!("{i:02}{quotes}").into())
            .collect::<Vec<_>>()
            .into_boxed_slice(),
    );
    let args = ArgSchema::new(
        (0..80)
            .map(|i| ArgDecl::new(&format!("a{i:02}"), ty.clone(), None, &quotes).unwrap())
            .collect(),
    );
    let scripts = packaged_scripts(move || {
        (0..80)
            .map(|i| PackagedScriptInfo {
                name: format!("tool{i:02}").into(),
                description: "λ".repeat(110),
                args: args.clone(),
            })
            .collect()
    });
    let mut cursor = Some("scripts".to_owned());
    let mut count = 0;
    while let Some(name) = cursor.take() {
        let page = json_doc(&named(&name, &scripts).unwrap());
        let members = page["members"].as_object().unwrap();
        for line in members.values() {
            assert_eq!(line.as_str().unwrap().chars().count(), 101);
        }
        assert!(!members.is_empty());
        assert!(page["members"].to_string().chars().count() <= LIST_CHARS + 2);
        count += members.len();
        assert!(count <= 80);
        cursor = page["next"].as_str().map(str::to_owned);
    }
    assert_eq!(count, 80);
    let first = json_doc(&named("scripts.tool00", &scripts).unwrap());
    assert!(first["next"].is_string());
    let count = first["args"].as_object().unwrap().len();
    assert!(count > 0 && count < 80);
    let mut cursor = first["next"].as_str().map(str::to_owned);
    let mut checked = count;
    while let Some(name) = cursor.take() {
        let arg = json_doc(&named(&name, &scripts).unwrap());
        checked += 1;
        assert!(checked <= 80);
        cursor = arg["next"].as_str().map(str::to_owned);
    }
    assert_eq!(checked, 80);
    let mut cursor = Some("scripts.tool00.a00".to_owned());
    let mut values = Vec::new();
    while let Some(name) = cursor.take() {
        let arg = json_doc(&named(&name, &scripts).unwrap());
        let chunk = arg["values"].as_array().unwrap();
        assert!(!chunk.is_empty());
        values.extend(chunk.iter().cloned());
        assert!(values.len() <= 60);
        cursor = arg["more"].as_str().map(str::to_owned);
    }
    assert_eq!(
        values,
        (0..60)
            .map(|i| json!(format!("{i:02}{quotes}")))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        json_doc(&named("scripts.tool00.a00:999", &scripts).unwrap())["values"],
        json!([])
    );
    let found = json_doc(&search("scripts", &scripts));
    assert!(found["members"].as_object().unwrap().len() < 80);
    assert!(
        found["omitted"]
            .as_str()
            .unwrap()
            .ends_with(" more matches")
    );
    assert!(found["members"].to_string().chars().count() <= LIST_CHARS + 2);
}
