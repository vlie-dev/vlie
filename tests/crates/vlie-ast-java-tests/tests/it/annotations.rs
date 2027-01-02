// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_ast_java::parse_java;
    use vlie_ast_java::{AnnotatedDeclarations, Annotation};
    use vlie_syntax::parser::AstNode;
    use vlie_syntax::parser::ParseMode;
    use vlie_syntax_kind::SyntaxKind;

    fn annotations(source: &str) -> Vec<Annotation> {
        parse_java(source, ParseMode::Full)
            .tree()
            .syntax()
            .descendants()
            .filter_map(Annotation::cast)
            .collect()
    }

    #[test]
    fn an_annotated_declaration_is_what_holds_the_annotation() {
        let annotated = |source: &str| -> Vec<Option<SyntaxKind>> {
            let mut declarations = AnnotatedDeclarations::default();
            annotations(source)
                .iter()
                .map(|a| declarations.annotated_by(a).map(|decl| decl.kind()))
                .collect()
        };
        assert_eq!(
            annotated(
                "@A package p;\n\
                 @A record R<@A T>(@A int c, int @A ... d) { <U> @A U m(@A int p) { return null; } }"
            ),
            [
                Some(SyntaxKind::PACKAGE_DECL),
                Some(SyntaxKind::RECORD_DECL),
                Some(SyntaxKind::TYPE_PARAM),
                Some(SyntaxKind::RECORD_COMPONENT),
                None,
                Some(SyntaxKind::METHOD_DECL),
                Some(SyntaxKind::PARAM),
            ]
        );
        assert_eq!(annotated("@A module m {}"), [Some(SyntaxKind::MODULE_DECL)]);
        // The one behind the first segment annotates that segment's member
        // type, and the ones of an array element modify the method.
        assert_eq!(
            annotated("class C { <T> @A @B(@A) a.@A X[][] m() { } @A X n() { } }"),
            [
                Some(SyntaxKind::METHOD_DECL),
                Some(SyntaxKind::METHOD_DECL),
                None,
                None,
                Some(SyntaxKind::METHOD_DECL),
            ]
        );
        // Annotations with no declaration after them annotate nothing.
        assert_eq!(annotated("@A @B"), [None, None]);
        assert_eq!(annotated("class C {} @A"), [None]);
    }

    #[test]
    fn the_children_of_a_node_are_read_once_for_all_its_annotations() {
        const COUNT: usize = 64;
        // Each nested annotation takes the finder to another node and back.
        let run = "@A(@B) ".repeat(COUNT);
        for source in [
            format!("class C {{ <T> {run} String m() {{ }} }}"),
            format!("class C<{run} T> {{ }}"),
            format!("record R({run} int a) {{ }}"),
            format!("class C {{ Object o = new {run} String(); }}"),
            format!("class C {{ {run} String m() {{ }} }}"),
        ] {
            let annotations = annotations(&source);
            assert_eq!(annotations.len(), 2 * COUNT, "{source}");
            let mut declarations = AnnotatedDeclarations::default();
            for annotation in &annotations {
                declarations.annotated_by(annotation);
            }
            assert!(
                declarations.children_read() <= 4 * COUNT,
                "{} children read: {source}",
                declarations.children_read()
            );
        }
    }
}

#[test]
fn modifier_annotations_distinguish_declaration_and_type_positions() {
    use vlie_ast_java::{
        AnnotatedDeclarations, Annotation, MethodDecl, modifier_annotations, parse_java,
    };
    use vlie_syntax::parser::{AstNode, ParseMode};

    let parsed = parse_java(
        "class C { @A <@B T> @C @D T[] m() { return null; } }",
        ParseMode::Full,
    );
    assert!(parsed.ok(), "{:?}", parsed.errors());
    let tree = parsed.tree();
    let method = tree
        .syntax()
        .descendants()
        .find_map(MethodDecl::cast)
        .unwrap();
    let names = |annotations: Vec<Annotation>| {
        annotations
            .iter()
            .map(|a| a.syntax().text().to_string().trim().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(modifier_annotations(method.syntax()).collect()),
        ["@A", "@C", "@D"]
    );
    let mut owners = AnnotatedDeclarations::default();
    for annotation in modifier_annotations(method.syntax()) {
        assert_eq!(
            owners.modified_by(&annotation).as_ref(),
            Some(method.syntax())
        );
        assert_eq!(
            owners.annotated_by(&annotation).as_ref(),
            Some(method.syntax())
        );
    }
    let type_parameter = tree
        .syntax()
        .descendants()
        .filter_map(Annotation::cast)
        .find(|a| a.syntax().text().to_string().trim() == "@B")
        .unwrap();
    assert!(owners.modified_by(&type_parameter).is_none());
    assert_eq!(
        owners.annotated_by(&type_parameter).unwrap().kind(),
        vlie_syntax_kind::SyntaxKind::TYPE_PARAM
    );
}

#[test]
fn detached_annotations_and_type_bounds_do_not_modify_declarations() {
    use vlie_ast_java::{
        AnnotatedDeclarations, Annotation, make, modifier_annotations, parse_java,
    };
    use vlie_core::JavaVersion;
    use vlie_syntax::parser::{AstNode, ParseMode};
    use vlie_syntax_kind::SyntaxKind;
    let name =
        make::Identifier::new("A", JavaVersion::LATEST, make::NameContext::Ordinary).unwrap();
    let detached = make::annotation(&name, &[], None);
    let mut owners = AnnotatedDeclarations::default();
    assert!(owners.modified_by(&detached).is_none());
    assert!(owners.annotated_by(&detached).is_none());
    let tree = parse_java(
        "@A record R<@B T extends @C Number>(@D T value) {}",
        ParseMode::Full,
    )
    .tree();
    let decl = tree
        .syntax()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::RECORD_DECL)
        .unwrap();
    assert_eq!(modifier_annotations(&decl).count(), 1);
    let annotations: Vec<_> = decl.descendants().filter_map(Annotation::cast).collect();
    assert_eq!(annotations.len(), 4);
    for (annotation, expected) in annotations.iter().zip([
        Some(SyntaxKind::RECORD_DECL),
        Some(SyntaxKind::TYPE_PARAM),
        None,
        Some(SyntaxKind::RECORD_COMPONENT),
    ]) {
        assert_eq!(
            owners.annotated_by(annotation).map(|node| node.kind()),
            expected
        );
        assert_eq!(
            owners.modified_by(annotation).map(|node| node.kind()),
            expected.filter(|kind| *kind == SyntaxKind::RECORD_DECL)
        );
    }
}
