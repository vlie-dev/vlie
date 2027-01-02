// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use vlie_extension_starlark::args::{ArgDecl, ArgSchema, ArgType};
use vlie_script_api::{
    PackagedScriptInfo, PackagedScripts,
    describe::{named, of_value},
    packaged_scripts,
    skills::{Catalog, read},
};

fn argument(name: &str, values: Vec<String>) -> ArgDecl {
    ArgDecl::new(
        name,
        ArgType::parse("enum", Some(values)).unwrap(),
        None,
        "A selection.",
    )
    .unwrap()
}

fn script(args: Vec<ArgDecl>) -> PackagedScripts {
    packaged_scripts(move || {
        vec![PackagedScriptInfo {
            name: "sample".into(),
            description: "A script.".into(),
            args: ArgSchema::new(args),
        }]
    })
}

fn doc(name: &str, scripts: &PackagedScripts) -> Value {
    serde_json::from_str(&named(name, scripts).unwrap().json()).unwrap()
}

#[test]
fn enum_paging_does_not_link_an_oversized_value_to_itself() {
    let one = "\"".repeat(999);
    let too_large = "\"".repeat(1000);
    let scripts = script(vec![
        argument("fits", vec![one, "next".into()]),
        argument("refused", vec![too_large, "after".into()]),
    ]);
    // JSON's quoting costs two characters and fit reserves two punctuation
    // characters, so 998 escaped quotes fit exactly in the 2,000 bound.
    let entry = doc("scripts.sample.fits", &scripts);
    assert_eq!(entry["values"], json!([]));
    assert_eq!(entry["more"], "scripts.sample.fits:1");
    assert_eq!(entry["next"], "scripts.sample.refused");
    let next = doc("scripts.sample.fits:1", &scripts);
    assert_eq!(next["values"], json!(["next"]));
    assert!(next.get("more").is_none());
    let entry = doc("scripts.sample.refused", &scripts);
    assert_eq!(entry["values"], json!([]));
    assert_eq!(entry["more"], "scripts.sample.refused:1");
    assert_eq!(
        doc("scripts.sample.refused:1", &scripts)["values"],
        json!(["after"])
    );
    let scripts = script(vec![
        argument("fits", vec!["\"".repeat(998), "next".into()]),
        argument("last", vec!["\"".repeat(999)]),
    ]);
    let last = doc("scripts.sample.last", &scripts);
    assert_eq!(last["values"], json!([]));
    assert!(last.get("more").is_none());
    let entry = doc("scripts.sample.fits", &scripts);
    assert_eq!(entry["values"], json!(["\"".repeat(998)]));
    assert_eq!(entry["more"], "scripts.sample.fits:1");
    assert_eq!(
        doc("scripts.sample.fits:1", &scripts)["values"],
        json!(["next"])
    );
    let scripts = script(vec![argument(
        "all_large",
        vec!["\"".repeat(999), "x".repeat(2001)],
    )]);
    let first = doc("scripts.sample.all_large", &scripts);
    assert_eq!(first["values"], json!([]));
    assert_eq!(first["more"], "scripts.sample.all_large:1");
    let last = doc("scripts.sample.all_large:1", &scripts);
    assert_eq!(last["values"], json!([]));
    assert!(last.get("more").is_none());
}

#[test]
fn maximal_pagination_offsets_are_empty_and_overflowing_offsets_are_refused() {
    let scripts = script(vec![argument("a", vec!["one".into()])]);
    for (name, key) in [("scripts", "members"), ("scripts.sample.a", "values")] {
        let from = format!("{name}:{}", usize::MAX);
        let entry = doc(&from, &scripts);
        assert_eq!(
            entry[key],
            if key == "members" {
                json!({})
            } else {
                json!([])
            }
        );
        assert!(entry.get("more").is_none());
        assert!(entry.get("next").is_none());
        assert!(named(&format!("{from}0"), &scripts).is_err());
        assert!(named(&format!("{name}:-1"), &scripts).is_err());
    }
}

#[test]
fn listing_description_truncates_at_unicode_character_boundary() {
    let scripts = packaged_scripts(|| {
        (99..=101)
            .map(|size| PackagedScriptInfo {
                name: format!("size{size}").into(),
                description: "🙂".repeat(size),
                args: ArgSchema::default(),
            })
            .collect()
    });
    let listing = doc("scripts", &scripts);
    assert_eq!(listing["members"]["scripts.size99"], "🙂".repeat(99));
    assert_eq!(listing["members"]["scripts.size100"], "🙂".repeat(100));
    assert_eq!(
        listing["members"]["scripts.size101"],
        format!("{}…", "🙂".repeat(100))
    );
}

#[test]
fn nested_type_expressions_keep_each_list_element_union_whole() {
    let scripts = packaged_scripts(Vec::new);
    for depth in 1..=16 {
        let mut expression = "MethodDecl | None".to_owned();
        for _ in 0..depth {
            expression = format!("list[None | {expression}]");
        }
        assert_eq!(
            doc(&format!("None | {expression}"), &scripts)["name"],
            "MethodDecl"
        );
        let value: Value =
            serde_json::from_str(&of_value(&expression, &scripts).unwrap().json()).unwrap();
        assert_eq!(value["items"], &expression[5..expression.len() - 1]);
    }
}

#[test]
fn build_embeds_all_bundled_reference_documents_and_only_expected_paths() {
    let files = [
        (
            "vlie-cli/references/exit-codes.md",
            include_str!("../../../../../skills/vlie-cli/references/exit-codes.md"),
        ),
        (
            "vlie-cli/references/fixes.md",
            include_str!("../../../../../skills/vlie-cli/references/fixes.md"),
        ),
        (
            "vlie-cli/references/navigation.md",
            include_str!("../../../../../skills/vlie-cli/references/navigation.md"),
        ),
        (
            "vlie-cli/references/refactors.md",
            include_str!("../../../../../skills/vlie-cli/references/refactors.md"),
        ),
        (
            "vlie-cli/references/worktrees.md",
            include_str!("../../../../../skills/vlie-cli/references/worktrees.md"),
        ),
        (
            "vlie-mcp/references/transactions.md",
            include_str!("../../../../../skills/vlie-mcp/references/transactions.md"),
        ),
    ];
    for (name, expected) in files {
        assert_eq!(
            read(Some(name), None),
            Some(json!(expected.replace("\r\n", "\n")))
        );
    }
    let cli = read(Some("vlie-cli"), None).unwrap();
    let refs = cli["references"]
        .as_array()
        .unwrap()
        .iter()
        .map(|value| value["path"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        refs,
        [
            "vlie-cli/references/exit-codes.md",
            "vlie-cli/references/fixes.md",
            "vlie-cli/references/navigation.md",
            "vlie-cli/references/refactors.md",
            "vlie-cli/references/worktrees.md"
        ]
    );
    assert!(read(Some("vlie-cli/references/missing.md"), None).is_none());
}

#[test]
fn empty_catalog_and_heading_only_sections_have_bounded_search_results() {
    let catalog = Catalog::new(&[]);
    assert_eq!(catalog.read(None, None).unwrap()["skills"], json!([]));
    assert_eq!(catalog.read(None, Some("zircon")).unwrap(), json!([]));
    assert!(catalog.read(Some("vlie-cli"), None).is_none());
    let catalog = Catalog::new(&[(
        "vlie-example/SKILL.md",
        concat!(
            "---\nname: vlie-example\ndescription: Example\n---\n",
            "# Zodiac\n# Zodiac\n# Zodiac\n# Zodiac\n# Zodiac\n# Zodiac\n"
        ),
    )]);
    let results = catalog.read(None, Some("zodiac")).unwrap();
    let sections = results.as_array().unwrap();
    assert_eq!(sections.len(), 5);
    assert!(sections.iter().all(|section| section["extract"] == ""));
    let listed = catalog.read(Some("vlie-example"), None).unwrap();
    assert_eq!(listed["sections"].as_array().unwrap().len(), 6);
    assert_eq!(
        catalog.read(Some("vlie-example/SKILL.md#Zodiac (6)"), None),
        Some(json!("# Zodiac\n"))
    );
}
