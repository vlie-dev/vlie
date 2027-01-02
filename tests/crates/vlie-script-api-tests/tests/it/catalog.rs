// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::{Value, json};
use vlie_script_api::{GLOBAL_AREA, Pass, TYPES, describe::named, packaged_scripts, stability};

#[test]
fn every_declaration_is_complete() {
    let mut types = BTreeSet::new();
    for ty in TYPES {
        assert!(types.insert(ty.name), "duplicate type {}", ty.name);
        assert!(!ty.doc.is_empty(), "{}", ty.name);
        let is_area = ty.name == GLOBAL_AREA || ty.name == "arg";
        assert!(is_area || !ty.example.is_empty(), "{}", ty.name);
        let mut members = BTreeSet::new();
        for field in ty.fields {
            assert!(members.insert(field.name), "{}.{}", ty.name, field.name);
            assert!(!field.doc.is_empty(), "{}.{}", ty.name, field.name);
            assert!(!field.ty.is_empty(), "{}.{}", ty.name, field.name);
        }
        for method in ty.methods {
            let at = format!("{}.{}", ty.name, method.name);
            assert!(members.insert(method.name), "{at}");
            assert!(!method.doc.is_empty(), "{at}");
            assert!(!method.returns.is_empty(), "{at}");
            assert!(!method.limits.is_empty(), "{at}");
            assert!(!method.example.is_empty(), "{at}");
            let mut params = BTreeSet::new();
            for param in method.params {
                assert!(params.insert(param.name), "{at}({})", param.name);
                assert!(!param.doc.is_empty(), "{at}({})", param.name);
                assert!(!param.ty.is_empty(), "{at}({})", param.name);
            }
            assert!(
                method.params.windows(2).all(|p| p[0].passed <= p[1].passed),
                "{at}"
            );
        }
    }
}

#[test]
fn every_descriptor_is_exposed_with_its_own_and_inherited_members() {
    let scripts = packaged_scripts(Vec::new);
    let read = |name: &str| -> Value {
        serde_json::from_str(&named(name, &scripts).unwrap().json()).unwrap()
    };
    for ty in TYPES {
        let entry = read(ty.name);
        assert_eq!(entry["name"], ty.name);
        assert_eq!(entry["doc"], ty.doc);
        if let Some(base) = ty.base {
            assert_eq!(entry["base"], base.name);
            for field in base.fields {
                assert_eq!(entry["fields"][field.name], field.ty);
            }
            for method in base.methods {
                assert_eq!(
                    stability(&format!("{}.{}", ty.name, method.name)),
                    Some(method.stability)
                );
                assert!(entry["methods"][method.name].is_string());
            }
        } else {
            assert!(entry.get("base").is_none());
        }
        for field in ty.fields {
            let key = format!("{}.{}", ty.name, field.name);
            let member = read(&key);
            assert_eq!(member["name"], key);
            assert_eq!(member["doc"], field.doc);
            assert_eq!(member["type"], field.ty);
            assert_eq!(member["always"], !field.optional);
            assert_eq!(member["stability"], "stable");
            assert!(stability(&key).is_none());
        }
        for method in ty.methods {
            let key = format!("{}.{}", ty.name, method.name);
            let member = read(&key);
            assert_eq!(member["returns"], method.returns);
            assert_eq!(member["doc"], method.doc);
            assert_eq!(member["stability"], method.stability.as_str());
            assert_eq!(member["limits"], method.limits);
            assert_eq!(member["errors"], json!(method.errors));
            assert_eq!(member["example"], method.example);
            assert_eq!(stability(&key), Some(method.stability));
            assert_eq!(
                member["params"].as_array().unwrap().len(),
                method.params.len()
            );
            for (param, actual) in method
                .params
                .iter()
                .zip(member["params"].as_array().unwrap())
            {
                assert_eq!(actual["name"], param.name);
                assert_eq!(actual["type"], param.ty);
                assert_eq!(actual["doc"], param.doc);
                assert_eq!(actual["default"], json!(param.default));
                assert_eq!(
                    actual["passed"],
                    match param.passed {
                        Pass::Positional => "by position",
                        Pass::Either => "by position or name",
                        Pass::Named => "by name",
                    }
                );
            }
            assert_eq!(
                member["modes"],
                if matches!(ty.name, "tx" | "edits") {
                    json!(["dry_run", "commit"])
                } else {
                    json!(["read_only", "dry_run", "commit"])
                }
            );
        }
    }
}

#[test]
fn stability_uses_call_owner_and_exact_member_spelling() {
    assert_eq!(stability("ws.files"), stability("workspace.files"));
    assert_eq!(
        stability("CTX.files"),
        Some(vlie_extension_starlark::Stability::Stable)
    );
    assert_eq!(
        stability("file.completions"),
        Some(vlie_extension_starlark::Stability::Experimental)
    );
    assert_eq!(stability("api"), stability("global.api"));
    assert!(stability("workspace.Files").is_none());
    assert!(stability("unknown.files").is_none());
    assert!(stability("file.path").is_none());
    assert!(stability("files").is_none());
}
