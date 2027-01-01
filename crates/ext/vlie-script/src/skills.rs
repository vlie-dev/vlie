// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Discovery of the skills shipped with the running binary.

use std::sync::LazyLock;

use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use serde_json::{Value, json};
use yaml_rust2::YamlLoader;

use crate::rank::{Entry, Index};

const FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/skills.rs"));

struct Section {
    name: String,
    path: String,
    heading: String,
    context: String,
    body: &'static str,
    api: Vec<String>,
}

struct Skill {
    name: &'static str,
    description: String,
    keywords: String,
    body: &'static str,
}

struct Catalog {
    files: &'static [(&'static str, &'static str)],
    skills: Vec<Skill>,
    sections: Vec<Section>,
    index: Index,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| Catalog::new(FILES));

impl Catalog {
    fn new(files: &'static [(&'static str, &'static str)]) -> Self {
        let mut skills = Vec::new();
        let mut sections = Vec::new();
        for &(path, text) in files {
            let (name, file) = path
                .split_once('/')
                .expect("invariant: embedded skill path");
            if file == "SKILL.md" {
                let (_, rest) = text
                    .split_once("---\n")
                    .expect("invariant: skill frontmatter");
                let (yaml, body) = rest.split_once("---\n").expect("invariant: skill body");
                let metadata =
                    YamlLoader::load_from_str(yaml).expect("invariant: validated skill metadata");
                let metadata = metadata
                    .first()
                    .expect("invariant: validated skill metadata");
                let description = metadata["description"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let keywords = metadata["keywords"]
                    .as_vec()
                    .into_iter()
                    .flatten()
                    .filter_map(yaml_rust2::Yaml::as_str)
                    .collect::<Vec<_>>()
                    .join(" ");
                skills.push(Skill {
                    name,
                    description,
                    keywords,
                    body,
                });
            }
        }
        for &(path, text) in files {
            let (name, file) = path
                .split_once('/')
                .expect("invariant: embedded skill path");
            let skill = skills
                .iter()
                .find(|skill| skill.name == name)
                .expect("invariant: reference belongs to a skill");
            let body = if file == "SKILL.md" { skill.body } else { text };
            let mut headings = Vec::new();
            let mut active = None;
            for (event, range) in Parser::new(body).into_offset_iter() {
                match event {
                    Event::Start(Tag::Heading { .. }) => {
                        active = Some((range.start, String::new()));
                    }
                    Event::Text(text) | Event::Code(text) => {
                        if let Some((_, heading)) = &mut active {
                            heading.push_str(&text);
                        }
                    }
                    Event::End(TagEnd::Heading(_)) => {
                        if let Some(heading) = active.take() {
                            headings.push(heading);
                        }
                    }
                    _ => {}
                }
            }
            if headings
                .first()
                .is_none_or(|(offset, _)| *offset > 0 && !body[..*offset].trim().is_empty())
            {
                headings.insert(0, (0, String::new()));
            }
            for (at, (start, heading)) in headings.iter().enumerate() {
                let end = headings
                    .get(at + 1)
                    .map_or(body.len(), |(offset, _)| *offset);
                // The bare file path always reads the entire file. An
                // empty fragment addresses text preceding its first heading.
                let base = format!("{path}#{heading}");
                let mut section_path = base.to_owned();
                let mut occurrence = 1;
                while sections
                    .iter()
                    .any(|section: &Section| section.path == section_path)
                {
                    occurrence += 1;
                    section_path = format!("{base} ({occurrence})");
                }
                let section_body = &body[*start..end];
                sections.push(Section {
                    name: name.to_owned(),
                    path: section_path,
                    heading: heading.to_owned(),
                    context: format!("{name} {} {}", skill.description, skill.keywords),
                    body: section_body,
                    api: api_calls(section_body),
                });
            }
        }
        let index = Index::new(sections.iter().map(|section| Entry {
            name: &section.path,
            context: &section.context,
            title: &section.heading,
            body: section.body,
        }));
        Self {
            files,
            skills,
            sections,
            index,
        }
    }
}

fn call(path: &str) -> String {
    format!("skills({})", json!(path))
}

/// Explicit live API references in a skill section.
fn api_calls(body: &str) -> Vec<String> {
    crate::api::TYPES
        .iter()
        .flat_map(|ty| {
            ty.methods.iter().filter_map(move |method| {
                let name = format!("{}.{}", ty.name, method.name);
                let expression = if ty.name == "global" {
                    format!("{}(", method.name)
                } else {
                    format!("{name}(")
                };
                let read = format!("api({})", json!(name));
                (body.contains(&expression) || body.contains(&read)).then_some(read)
            })
        })
        .collect()
}

/// A short prose extract, skipping markup that has no useful content.
fn extract(body: &str) -> String {
    const MAX_CHARS: usize = 160;
    let mut in_code = false;
    for line in body.lines().map(str::trim) {
        if line.starts_with("```") || line.starts_with("~~~") {
            in_code = !in_code;
            continue;
        }
        if in_code || line.is_empty() || line.starts_with(['#', '|']) {
            continue;
        }
        let text = line.split_whitespace().collect::<Vec<_>>().join(" ");
        return if text.chars().count() > MAX_CHARS {
            format!("{}…", text.chars().take(MAX_CHARS - 1).collect::<String>())
        } else {
            text
        };
    }
    String::new()
}

/// Returns the requested level of the embedded skill catalog.
pub(crate) fn read(name: Option<&str>, search: Option<&str>) -> Option<Value> {
    CATALOG.read(name, search)
}

impl Catalog {
    fn read(&self, name: Option<&str>, search: Option<&str>) -> Option<Value> {
        match (name, search) {
            (None, None) => Some(json!({
                "about": concat!(
                    "Read a skill by name or search with skills(search = \"words or prompt\"). ",
                    "Search in English even when the user writes in another language."
                ),
                "skills": self.skills.iter().map(|skill| json!({
                    "name": skill.name,
                    "description": skill.description,
                    "call": call(skill.name)
                })).collect::<Vec<_>>()
            })),
            (Some(name), None) => self.named(name),
            (None, Some(query)) => Some(json!(
                self.index
                    .search(query)
                    .into_iter()
                    .take(5)
                    .map(|(index, score)| {
                        let section = &self.sections[index];
                        json!({
                            "skill": section.name,
                            "section": section.heading,
                            "extract": extract(section.body),
                            "score": score,
                            "call": call(&section.path),
                            "path": section.path,
                            "api": section.api
                        })
                    })
                    .collect::<Vec<_>>()
            )),
            _ => None,
        }
    }

    fn named(&self, name: &str) -> Option<Value> {
        if let Some(skill) = self.skills.iter().find(|skill| skill.name == name) {
            let sections = self
                .sections
                .iter()
                .filter(|section| section.name == name)
                .map(|section| {
                    json!({
                        "path": section.path,
                        "heading": section.heading,
                        "call": call(&section.path)
                    })
                })
                .collect::<Vec<_>>();
            let references = self
                .files
                .iter()
                .filter_map(|(path, _)| {
                    path.strip_prefix(name)
                        .and_then(|path| path.strip_prefix("/references/"))
                        .map(|_| json!({"path": path, "call": call(path)}))
                })
                .collect::<Vec<_>>();
            return Some(json!({
                "name": name,
                "body": skill.body,
                "sections": sections,
                "references": references
            }));
        }
        if let Some((_, text)) = self.files.iter().find(|(path, _)| *path == name) {
            return Some(json!(text));
        }
        self.sections
            .iter()
            .find(|section| section.path == name)
            .map(|section| json!(section.body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_prompt_relevance() {
        let mut first = 0;
        let mut top_three = 0;
        let mut total = 0;
        let mut missed = Vec::new();
        let mut least_expected_score = f64::INFINITY;
        for line in
            include_str!("../../../../tests/crates/vlie-script-tests/tests/skill-prompts.tsv")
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
            "../../../../tests/crates/vlie-script-tests/tests/unrelated-skill-prompts.txt"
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
        for section in &catalog.sections {
            assert_eq!(catalog.named(&section.path), Some(json!(section.body)));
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
        for section in &CATALOG.sections {
            assert_eq!(
                read(Some(&section.path), None).unwrap(),
                json!(section.body)
            );
        }
        assert!(read(Some("workspace/skills/evil"), None).is_none());
    }
}
