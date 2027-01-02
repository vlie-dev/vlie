// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_sync_core::nested::wire::pom::*;
use vlie_test_mocks::MemoryWorkspaceSource;

/// The artifact and scope of each dependency the module in `module` of the
/// Maven build in `poms`, which names each POM's directory and content.
fn declared_by(poms: &[(&str, &str)], module: &str) -> Vec<(String, String)> {
    let root = Path::new("/virtual/build");
    let mut source = MemoryWorkspaceSource::new(root);
    for (dir, xml) in poms {
        source.file(root.join(dir).join("pom.xml"), xml);
    }
    let texts = inherited_poms_cached(&root.join(module), root, &mut PomReadCache::new(&source));
    let docs: Vec<roxmltree::Document> = texts
        .iter()
        .filter_map(|xml| roxmltree::Document::parse(xml).ok())
        .collect();
    declared_dependencies(&docs)
        .into_iter()
        .map(|dep| (dep.artifact, dep.scope))
        .collect()
}

fn dependency(artifact: &str, rest: &str) -> String {
    format!(
        "<dependency><groupId>g</groupId><artifactId>{artifact}</artifactId>{rest}</dependency>"
    )
}

fn pom(head: &str, dependencies: &[String]) -> String {
    let dependencies = dependencies.concat();
    format!("<project>{head}<dependencies>{dependencies}</dependencies></project>")
}

const PARENT: &str = "<groupId>g</groupId><artifactId>parent</artifactId><version>1</version>";

fn pairs(declared: &[(String, String)]) -> Vec<(&str, &str)> {
    declared
        .iter()
        .map(|(artifact, scope)| (artifact.as_str(), scope.as_str()))
        .collect()
}

/// REQ-9759: a module inherits from the POM beside it only when that is the
/// parent it names, and from none on disk where `relativePath` is empty.
#[test]
fn a_pom_inherits_only_from_the_parent_it_names() {
    let parent = pom(PARENT, &[dependency("inherited", "")]);
    let inherits = |parent_reference: &str| {
        let head = format!("<parent>{parent_reference}</parent><artifactId>sub</artifactId>");
        let sub = pom(&head, &[dependency("own", "")]);
        declared_by(&[(".", &parent), ("sub", &sub)], "sub").len() == 2
    };
    assert!(inherits(PARENT));
    assert!(inherits(&format!(
        "{PARENT}<relativePath>..</relativePath>"
    )));
    assert!(inherits(
        "<groupId>g</groupId><artifactId>parent</artifactId><version>${revision}</version>"
    ));
    assert!(!inherits(&format!("{PARENT}<relativePath/>")));
    assert!(!inherits(&format!("{PARENT}<relativePath></relativePath>")));
    assert!(!inherits(
        "<groupId>g</groupId><artifactId>other</artifactId><version>1</version>"
    ));
    assert!(!inherits(
        "<groupId>g</groupId><artifactId>parent</artifactId><version>2</version>"
    ));
}

/// REQ-9759: a module that declares a dependency its parent declares too
/// takes its own scope for it. One with another classifier is another
/// dependency.
#[test]
fn a_pom_narrows_a_dependency_it_inherits() {
    let parent = pom(
        PARENT,
        &[
            dependency("lib", ""),
            dependency("lib", "<classifier>tests</classifier>"),
            dependency("other", ""),
        ],
    );
    let head = format!("<parent>{PARENT}</parent><artifactId>sub</artifactId>");
    let sub = pom(&head, &[dependency("lib", "<scope>test</scope>")]);
    let declared = declared_by(&[(".", &parent), ("sub", &sub)], "sub");
    assert_eq!(
        pairs(&declared),
        [("lib", "test"), ("lib", "compile"), ("other", "compile")]
    );
}

/// A POM that doesn't parse, or names itself its parent, ends the chain.
#[test]
fn a_broken_or_circular_pom_chain_ends() {
    let own = [dependency("own", "")];
    let head = format!("<parent>{PARENT}</parent><artifactId>sub</artifactId>");
    let sub = pom(&head, &own);
    let declared = declared_by(&[(".", "<project"), ("sub", &sub)], "sub");
    assert_eq!(pairs(&declared), [("own", "compile")]);

    let circular = format!(
        "<parent>{PARENT}<relativePath>pom.xml</relativePath></parent>\
         <artifactId>parent</artifactId>"
    );
    let declared = declared_by(&[("sub", &pom(&circular, &own))], "sub");
    assert_eq!(pairs(&declared), [("own", "compile")]);

    assert!(declared_by(&[("sub", "<project")], "sub").is_empty());
    assert!(declared_by(&[("sub", &sub)], "gone").is_empty());
}

/// A comment splits no name, and an element that holds only space states
/// nothing.
#[test]
fn a_comment_or_an_empty_element_in_a_pom_states_nothing() {
    let head = format!("<parent>{PARENT}</parent><artifactId>sub</artifactId>");
    let sub = pom(
        &head,
        &[
            dependency("li<!-- of ours -->b", "<scope><!-- why -->test</scope>"),
            dependency("other", "<scope> </scope><type>\n</type>"),
        ],
    );
    let parent = pom(PARENT, &[dependency("other", "<scope>test</scope>")]);
    let declared = declared_by(&[(".", &parent), ("sub", &sub)], "sub");
    assert_eq!(pairs(&declared), [("lib", "test"), ("other", "compile")]);
}

/// A chain holds only the POMs that parse, up to the first that doesn't.
#[test]
fn a_pom_that_does_not_parse_is_not_in_the_chain() {
    let root = Path::new("/virtual/build");
    let sub = root.join("sub");
    let mut source = MemoryWorkspaceSource::new(root);
    let head = format!("<parent>{PARENT}</parent><artifactId>sub</artifactId>");
    source.file(sub.join("pom.xml"), pom(&head, &[]));
    source.file(root.join("pom.xml"), "<project");
    assert_eq!(
        inherited_poms_cached(&sub, root, &mut PomReadCache::new(&source)),
        [pom(&head, &[])]
    );
    assert!(inherited_poms_cached(root, root, &mut PomReadCache::new(&source)).is_empty());
}

#[test]
fn a_pom_chain_does_not_read_special_external_or_nonproject_parents() {
    let root = Path::new("/virtual/build");
    let child = root.join("sub");
    let parent = root.join("pom.xml");
    let outside = Path::new("/virtual/external/pom.xml");
    let mut source = MemoryWorkspaceSource::new(root);
    let head = format!("<parent>{PARENT}</parent><artifactId>sub</artifactId>");
    let own = pom(&head, &[dependency("own", "")]);
    source.file(child.join("pom.xml"), &own);
    source.special(&parent);
    assert_eq!(
        inherited_poms_cached(&child, root, &mut PomReadCache::new(&source)),
        std::slice::from_ref(&own)
    );
    source.unreadable(&parent);
    assert_eq!(
        inherited_poms_cached(&child, root, &mut PomReadCache::new(&source)),
        std::slice::from_ref(&own)
    );
    source.file(outside, pom(PARENT, &[dependency("external", "")]));
    source.link(&parent, outside);
    assert_eq!(
        inherited_poms_cached(&child, root, &mut PomReadCache::new(&source)),
        std::slice::from_ref(&own)
    );
    source.file(&parent, format!("<settings>{PARENT}</settings>"));
    assert_eq!(
        inherited_poms_cached(&child, root, &mut PomReadCache::new(&source)),
        [own]
    );
    assert!(inherited_poms_cached(root, root, &mut PomReadCache::new(&source)).is_empty());
}

#[test]
fn pom_dependency_identity_and_metadata_are_preserved_across_inheritance() {
    let own = r#"<project><groupId>g</groupId><dependencies>
        <dependency><groupId>${project.groupId}</groupId><artifactId>lib</artifactId><version>${revision}</version><scope>test</scope><optional>TrUe</optional><exclusions><exclusion><groupId>excluded</groupId><artifactId>*</artifactId></exclusion><exclusion><groupId>invalid</groupId></exclusion></exclusions></dependency>
        <dependency><groupId>${unresolved.group}</groupId><artifactId>unknown</artifactId><version>2</version></dependency>
        <dependency><groupId>g</groupId><artifactId>bom</artifactId><scope>import</scope></dependency>
        <dependency><artifactId>malformed</artifactId></dependency>
        </dependencies></project>"#;
    let parent = r#"<project><dependencies>
        <dependency><groupId>g</groupId><artifactId>lib</artifactId></dependency>
        <dependency><groupId>g</groupId><artifactId>lib</artifactId><type>zip</type></dependency>
        <dependency><groupId>g</groupId><artifactId>lib</artifactId><classifier>tests</classifier></dependency>
        </dependencies></project>"#;
    let docs = [
        roxmltree::Document::parse(own).unwrap(),
        roxmltree::Document::parse(parent).unwrap(),
    ];
    let declared = declared_dependencies(&docs);
    assert_eq!(
        declared
            .iter()
            .map(|d| d.artifact.as_str())
            .collect::<Vec<_>>(),
        ["lib", "unknown", "lib", "lib"]
    );
    assert_eq!(declared[0].group.as_deref(), Some("g"));
    assert_eq!(declared[0].scope, "test");
    assert!(declared[0].optional);
    assert_eq!(declared[0].version, None);
    assert_eq!(
        declared[0].exclusions,
        [("excluded".to_owned(), "*".to_owned())]
    );
    assert_eq!(declared[1].group, None);
    assert_eq!(declared[1].version.as_deref(), Some("2"));
    assert!(
        declared[2..]
            .iter()
            .all(|d| d.scope == "compile" && !d.optional)
    );
    assert!(declared_dependencies(&[]).is_empty());
}
