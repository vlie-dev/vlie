// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use serde_json::json;
use vlie_script_api::skills::{Catalog, read};

#[test]
fn skill_prompt_relevance() {
    let mut first = 0;
    let mut top_three = 0;
    let mut total = 0;
    let mut missed = Vec::new();
    let mut least_expected_score = f64::INFINITY;
    for line in include_str!("../skill-prompts.tsv").lines() {
        let mut fields = line.splitn(3, '\t');
        let skill = fields.next().unwrap();
        let section = fields.next().unwrap();
        let prompt = fields.next().unwrap();
        let result = read(None, Some(prompt)).unwrap();
        let matches = result.as_array().unwrap();
        first += usize::from(matches.first().is_some_and(|hit| hit["skill"] == skill));
        let found = matches
            .iter()
            .take(3)
            .any(|hit| hit["skill"] == skill && hit["section"] == section);
        top_three += usize::from(found);
        let expected = matches
            .iter()
            .find(|hit| hit["skill"] == skill && hit["section"] == section);
        let score = expected.map_or(0.0, |hit| hit["score"].as_f64().unwrap());
        least_expected_score = least_expected_score.min(score);
        assert!(
            score > 0.0,
            "missing expected section {skill}/{section} for {prompt}: {matches:?}"
        );
        if !found {
            missed.push(format!("{prompt}: {matches:?}"));
        }
        total += 1;
    }
    let mut strongest_unrelated_score: f64 = 0.0;
    let mut unrelated_count = 0;
    for prompt in include_str!("../unrelated-skill-prompts.txt").lines() {
        let unrelated = read(None, Some(prompt)).unwrap();
        unrelated_count += 1;
        for hit in unrelated.as_array().unwrap() {
            strongest_unrelated_score =
                strongest_unrelated_score.max(hit["score"].as_f64().unwrap());
        }
        assert!(
            unrelated
                .as_array()
                .unwrap()
                .iter()
                .all(|hit| hit["score"].as_f64().unwrap() < least_expected_score),
            "{prompt}: {unrelated}, least expected score {least_expected_score}"
        );
    }
    assert!(unrelated_count >= 18 && strongest_unrelated_score > 0.0);
    println!(
        "Unrelated prompts: {unrelated_count}, max score {strongest_unrelated_score:.6}, min expected {least_expected_score:.6}"
    );
    assert!(
        total >= 40 && first * 10 >= total * 9 && top_three * 10 >= total * 9,
        "first {first}, top three {top_three}, total {total}: {}",
        missed.join("\n")
    );
    println!("Expected skill first: {first}/{total}; section in first three: {top_three}/{total}");
}

#[test]
fn reads_whole_reference_and_preface_independently() {
    const REFERENCE: &str =
        "Intro paragraph.\n\n## First\nSection body.\n## First\nAnother body.\n";
    let catalog = Catalog::new(&[
        (
            "vlie-example/SKILL.md",
            concat!(
                "---\nname: vlie-example\ndescription: Example\n",
                "keywords: [example]\n---\n# Example\nBody"
            ),
        ),
        ("vlie-example/references/guide.md", REFERENCE),
    ]);
    assert_eq!(
        catalog.read(Some("vlie-example/references/guide.md"), None),
        Some(json!(REFERENCE))
    );
    assert_eq!(
        catalog.read(Some("vlie-example/references/guide.md#"), None),
        Some(json!("Intro paragraph.\n\n"))
    );
    for (path, expected) in [
        ("vlie-example/SKILL.md#Example", "# Example\nBody"),
        ("vlie-example/references/guide.md#", "Intro paragraph.\n\n"),
        (
            "vlie-example/references/guide.md#First",
            "## First\nSection body.\n",
        ),
        (
            "vlie-example/references/guide.md#First (2)",
            "## First\nAnother body.\n",
        ),
    ] {
        assert_eq!(catalog.read(Some(path), None), Some(json!(expected)));
    }
}

#[test]
fn extracts_skip_markup_and_bound_prose() {
    let catalog = Catalog::new(&[(
        "vlie-example/SKILL.md",
        concat!(
            "---\nname: vlie-example\ndescription: Example\n---\n",
            "# Heading\n| Header | Column |\n```sh\ncommand\n```\nA   useful   line.\n",
            "## Long\n",
            "word word word word word word word word word word ",
            "word word word word word word word word word word ",
            "word word word word word word word word word word ",
            "word word word word word word word word word word\n",
            "## Empty\n~~~\ncode-only\n~~~\n",
        ),
    )]);
    let short = catalog.read(None, Some("useful")).unwrap();
    assert_eq!(short[0]["extract"], "A useful line.");
    let long = catalog.read(None, Some("word")).unwrap();
    let extract = long[0]["extract"].as_str().unwrap();
    assert_eq!(extract.chars().count(), 160);
    assert!(extract.ends_with('…'));
    let empty = catalog.read(None, Some("code-only")).unwrap();
    assert_eq!(empty[0]["extract"], "");
}

#[test]
fn skill_misses_and_round_trip() {
    for prompt in [
        "the and of",
        "about",
        "if there is no not have where why who we",
        "quasars nebulae",
        "banana smoothie",
    ] {
        assert_eq!(read(None, Some(prompt)).unwrap(), json!([]));
    }
    let index = read(None, None).unwrap();
    for skill in index["skills"].as_array().unwrap() {
        let name = skill["name"].as_str().unwrap();
        let entry = read(Some(name), None).unwrap();
        for section in entry["sections"].as_array().unwrap() {
            let path = section["path"].as_str().unwrap();
            let body = read(Some(path), None).unwrap();
            let file = path.split_once('#').unwrap().0;
            let whole = read(Some(file), None).unwrap();
            assert!(
                whole.as_str().unwrap().contains(body.as_str().unwrap()),
                "{path}"
            );
        }
    }
    assert!(read(Some("workspace/skills/evil"), None).is_none());
}

#[test]
fn catalog_lists_skills_and_searches_sections_with_explicit_api_references() {
    let catalog = Catalog::new(&[
        (
            "vlie-example/SKILL.md",
            "---\nname: vlie-example\ndescription: Zigzag\nkeywords: [quartz, 1]\n---\n# First\nUse workspace.files() to inspect zircon.\n## Second `heading`\nUse api(\"workspace.find\") for quartz.\n## Second `heading`\nAlternate zircon.",
        ),
        ("vlie-example/references/whole.md", "Single paragraph."),
        (
            "vlie-other/SKILL.md",
            "---\nname: vlie-other\n---\n# Unrelated\nA different subject.",
        ),
    ]);
    let overview = catalog.read(None, None).unwrap();
    assert_eq!(overview["skills"].as_array().unwrap().len(), 2);
    assert_eq!(overview["skills"][0]["description"], "Zigzag");
    assert_eq!(overview["skills"][1]["description"], "");
    let skill = catalog.read(Some("vlie-example"), None).unwrap();
    let sections = skill["sections"].as_array().unwrap();
    assert_eq!(sections.len(), 4);
    assert_eq!(sections[1]["heading"], "Second heading");
    assert_eq!(
        sections[2]["path"],
        "vlie-example/SKILL.md#Second heading (2)"
    );
    assert_eq!(sections[3]["path"], "vlie-example/references/whole.md#");
    assert_eq!(
        skill["references"][0]["path"],
        "vlie-example/references/whole.md"
    );
    assert_eq!(
        catalog.read(Some("vlie-example/references/whole.md#"), None),
        Some(json!("Single paragraph."))
    );
    let hits = catalog.read(None, Some("zircon")).unwrap();
    let first = hits
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["section"] == "First")
        .unwrap();
    assert_eq!(first["api"], json!(["api(\"workspace.files\")"]));
    let hits = catalog.read(None, Some("quartz")).unwrap();
    let second = hits
        .as_array()
        .unwrap()
        .iter()
        .find(|hit| hit["section"] == "Second heading")
        .unwrap();
    assert_eq!(
        second["api"],
        json!(["api(\"workspace.find\")", "api(\"global.api\")"])
    );
    assert!(catalog.read(Some("vlie-example"), Some("quartz")).is_none());
}

#[test]
fn embedded_build_catalog_contains_the_packaged_skill_sources() {
    for (name, expected) in [
        (
            "vlie-cli/SKILL.md",
            include_str!("../../../../../skills/vlie-cli/SKILL.md"),
        ),
        (
            "vlie-mcp/SKILL.md",
            include_str!("../../../../../skills/vlie-mcp/SKILL.md"),
        ),
    ] {
        assert_eq!(
            read(Some(name), None),
            Some(json!(expected.replace("\r\n", "\n")))
        );
    }
    assert!(read(Some("README.md"), None).is_none());
    assert!(read(Some("vlie-cli/README.md"), None).is_none());
}
