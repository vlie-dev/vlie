// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use serde_json::json;
    use vlie_script_api::skills::{Catalog, read, extract, embedded_catalog};

    #[test]
    fn skill_prompt_relevance() {
        let mut first = 0;
        let mut top_three = 0;
        let mut total = 0;
        let mut missed = Vec::new();
        let mut least_expected_score = f64::INFINITY;
        for line in
            include_str!("../../skill-prompts.tsv")
                .lines()
        {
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
        for prompt in include_str!(
            "../../unrelated-skill-prompts.txt"
        )
        .lines()
        {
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
        println!(
            "Expected skill first: {first}/{total}; section in first three: {top_three}/{total}"
        );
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
            catalog.named("vlie-example/references/guide.md"),
            Some(json!(REFERENCE))
        );
        assert_eq!(
            catalog.named("vlie-example/references/guide.md#"),
            Some(json!("Intro paragraph.\n\n"))
        );
        for section in catalog.sections() {
            assert_eq!(catalog.named(section.0), Some(json!(section.1)));
        }
    }

    #[test]
    fn extracts_skip_markup_and_bound_prose() {
        assert_eq!(
            extract("# Heading\n| Header | Column |\n```sh\ncommand\n```\nA   useful   line."),
            "A useful line."
        );
        assert_eq!(extract(&"word ".repeat(100)).chars().count(), 160);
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
        for section in embedded_catalog().sections() {
            assert_eq!(
                read(Some(section.0), None).unwrap(),
                json!(section.1)
            );
        }
        assert!(read(Some("workspace/skills/evil"), None).is_none());
    }
}
