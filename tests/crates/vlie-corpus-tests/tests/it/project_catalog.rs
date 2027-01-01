// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_real_project_corpus::projects::{Language, Model, all};

/// Expected active Java projects, with the catalog's documented exclusion.
const JAVA_PROJECTS: usize = 99;
/// Expected projects in each of the other language categories (REQ-7078).
const PROJECTS_PER_CATEGORY: usize = 100;

/// REQ-9711: every project names a full commit, never a branch.
#[test]
fn every_project_is_pinned_to_a_full_commit() {
    for project in all() {
        assert_eq!(
            project.commit.len(),
            40,
            "{} must name a full 40-hex commit",
            project.name
        );
        assert!(
            project.commit.chars().all(|c| c.is_ascii_hexdigit()),
            "{} names {:?}, not a commit",
            project.name,
            project.commit
        );
    }
}

/// REQ-7078: each language category holds its documented active project count.
#[test]
fn each_language_category_holds_its_documented_project_count() {
    let java = all().filter(|p| p.language == Language::Java).count();
    let kotlin = all().filter(|p| p.language == Language::Kotlin).count();
    let mixed = all().filter(|p| p.language == Language::Mixed).count();
    assert_eq!(java, JAVA_PROJECTS);
    assert_eq!(kotlin, PROJECTS_PER_CATEGORY);
    assert_eq!(mixed, PROJECTS_PER_CATEGORY);
    assert_eq!(all().count(), JAVA_PROJECTS + 2 * PROJECTS_PER_CATEGORY);
}

/// REQ-7075: each long-term support release from Java 8 on is a project of
/// its own, modeled at its own feature version.
#[test]
fn every_long_term_support_jdk_is_a_project() {
    let trees: Vec<(&str, u8)> = all()
        .filter_map(|p| match p.model {
            Model::OpenJdk { feature } => Some((p.name, feature)),
            _ => None,
        })
        .collect();
    assert_eq!(
        trees,
        [
            ("openjdk-8", 8),
            ("openjdk-11", 11),
            ("openjdk-17", 17),
            ("openjdk-21", 21),
            ("openjdk-25", 25),
        ]
    );
}

/// REQ-3751: every declared build property needs a name and a reason.
#[test]
fn build_properties_have_names_and_reasons() {
    for project in all() {
        for property in project.build_properties {
            assert!(
                !property.name.trim().is_empty(),
                "{} has a build property without a name",
                project.name
            );
            assert!(
                !property.reason.trim().is_empty(),
                "{} build property {} needs a reason",
                project.name,
                property.name
            );
        }
    }
}

#[test]
fn project_names_and_repos_are_unique() {
    let total = all().count();
    let mut names: Vec<&str> = all().map(|p| p.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), total, "duplicate project name");

    let mut repos: Vec<String> = all().map(|p| p.repo.to_ascii_lowercase()).collect();
    repos.sort_unstable();
    repos.dedup();
    assert_eq!(repos.len(), total, "duplicate GitHub repository");
}
