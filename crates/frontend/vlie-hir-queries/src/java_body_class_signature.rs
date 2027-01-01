// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The class types a Java local or anonymous class writes in its signatures,
//! with the range of each name: the item tree drops the ranges and never
//! reads a class declared in a body, so the list is read from the class's
//! declaration as owned data, which crosses no query boundary as a node
//! does.

use smol_str::SmolStr;
use vlie_parse_queries::{SyntaxElement, SyntaxNode};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

/// Where in a body class's declaration a signature type is written, which
/// decides the scopes its names are read in (JLS 6.3, 8.1.4).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BodyClassSignaturePlace {
    /// A bound in the class's own type parameter section.
    TypeParameterBound,
    /// The class's `extends` or `implements` clause.
    SupertypeClause,
    /// A record component, or the signature of a field, method or
    /// constructor the class declares.
    Member,
}

/// A class type written in the signature of a Java local or anonymous class,
/// as [`java_body_class_signatures`] lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BodyClassSignatureType {
    /// The written identifier of each segment, its qualifier's first, aligned
    /// with [`Self::segments`]. Storing only the flat names avoids duplicating
    /// nested generic argument subtrees (`O(N)` in generic nesting depth).
    pub names: Box<[SmolStr]>,
    /// The range of each name the type writes, its qualifier's first; the
    /// last is where a diagnostic about the type points.
    pub segments: Box<[rowan::TextRange]>,
    /// Where each `.` between two of [`Self::segments`] starts, so the `.`
    /// before segment `i` is `dots[i - 1]`; javac reports a missing member
    /// type there.
    pub dots: Box<[rowan::TextSize]>,
    /// The type parameters the member whose signature holds the type
    /// declares, a generic method's or constructor's; empty everywhere
    /// else.
    pub member_type_params: Box<[vlie_item_tree::TypeParam]>,
    /// Where in the class's declaration the type is written.
    pub place: BodyClassSignaturePlace,
}

/// Each local and anonymous class the Java `file` declares at any depth,
/// with the class types it writes in a signature, in document order: a local
/// class's own type parameters' bounds, its `extends` and `implements`
/// clauses and a record's components, and in each method, constructor and
/// field it declares the return type, the parameter types, the `throws`
/// clause, the type parameters' bounds and the field type, each type
/// argument a type of its own. A qualifier is part of the type it
/// qualifies. Annotations, bodies, initializers, an anonymous class's base
/// type, which the creating body's walk reads, and the members of a member
/// type are left out, the last because the member type is a class of its
/// own. An enum's or a record's `extends` clause is left out too, as javac's
/// parser rejects it. Empty for a file in any other language.
pub fn java_body_class_signatures<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> Vec<(TypeId<'db>, Vec<BodyClassSignatureType>)> {
    if file.language(db) != vlie_core::Language::Java {
        return Vec::new();
    }
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let mut out = Vec::new();
    let bodies = crate::file_functions(db, file)
        .into_iter()
        .chain(crate::file_field_initializers(db, file));
    for func in bodies {
        let body = &crate::function_body(db, func).body;
        if body.local_classes.is_empty() && body.anonymous_classes.is_empty() {
            continue;
        }
        let base = crate::body_base_offset(db, func);
        let local = body
            .local_classes
            .iter()
            .enumerate()
            .filter_map(|(i, info)| {
                let index = u32::try_from(i).ok()?;
                let tid = crate::local_class_type_id(db, body, func, index)?;
                Some((tid, info.declaration_site.node_in_file(&root, base)))
            });
        let anonymous = body
            .anonymous_classes
            .iter()
            .enumerate()
            .filter_map(|(i, info)| {
                let index = u32::try_from(i).ok()?;
                let tid = crate::anonymous_class_type_id(db, func, index);
                Some((
                    tid,
                    info.declaration_site.as_ref()?.node_in_file(&root, base),
                ))
            });
        for (class, decl) in local.chain(anonymous) {
            if let Some(decl) = decl {
                out.push((class, signature_types(&decl)));
            }
        }
    }
    out
}

/// The signature types of the class `decl` declares, a local class's
/// declaration or an anonymous class's creation.
fn signature_types(decl: &SyntaxNode) -> Vec<BodyClassSignatureType> {
    use BodyClassSignaturePlace::{Member, SupertypeClause, TypeParameterBound};
    let mut out = Vec::new();
    // A local class's own type parameters; an anonymous class declares none.
    if let Some(list) = decl
        .children()
        .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
    {
        signature_types_in(&list, &[], TypeParameterBound, &mut out);
    }
    let enum_or_record = matches!(decl.kind(), SyntaxKind::ENUM_DECL | SyntaxKind::RECORD_DECL);
    for clause in decl.children().filter(|c| match c.kind() {
        SyntaxKind::SUPER_CLASS | SyntaxKind::IMPLEMENTS_LIST => true,
        SyntaxKind::EXTENDS_LIST => !enum_or_record,
        _ => false,
    }) {
        signature_types_in(&clause, &[], SupertypeClause, &mut out);
    }
    // A record's header lists its components, which see the record's
    // members as its body does (JLS 8.10.1).
    if decl.kind() == SyntaxKind::RECORD_DECL
        && let Some(components) = decl.children().find(|c| c.kind() == SyntaxKind::PARAM_LIST)
    {
        signature_types_in(&components, &[], Member, &mut out);
    }
    // An enum's members follow its constants in the enum body, as a class's
    // stand in its class body.
    let Some(body) = decl
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
    else {
        return out;
    };
    for member in body.children() {
        if !matches!(
            member.kind(),
            SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL | SyntaxKind::FIELD_DECL
        ) {
            continue;
        }
        let type_params = member
            .children()
            .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
            .map(|list| vlie_item_tree::java_type_params(&list))
            .unwrap_or_default();
        for part in member.children().filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::CLASS_TYPE
                    | SyntaxKind::ARRAY_TYPE
                    | SyntaxKind::TYPE_PARAM_LIST
                    | SyntaxKind::PARAM_LIST
                    | SyntaxKind::THROWS_LIST
            )
        }) {
            signature_types_in(&part, &type_params, Member, &mut out);
        }
    }
    out
}

/// The class types `part` of a signature holds, each outermost class type
/// and each type argument, reached through type syntax alone: a type in an
/// annotation of a parameter or a type use is the annotation's.
fn signature_types_in(
    part: &SyntaxNode,
    member_type_params: &[vlie_item_tree::TypeParam],
    place: BodyClassSignaturePlace,
    out: &mut Vec<BodyClassSignatureType>,
) {
    let mut stack = vec![part.clone()];
    let mut children = Vec::new();
    while let Some(node) = stack.pop() {
        let is_outer_class_type = node.kind() == SyntaxKind::CLASS_TYPE
            && !node
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::CLASS_TYPE);
        if is_outer_class_type {
            let mut names = Vec::new();
            let mut segments = Vec::new();
            let mut dots = Vec::new();
            collect_class_type_segments(&node, &mut names, &mut segments, &mut dots);
            if !segments.is_empty() {
                out.push(BodyClassSignatureType {
                    names: names.into_boxed_slice(),
                    segments: segments.into_boxed_slice(),
                    dots: dots.into_boxed_slice(),
                    member_type_params: member_type_params.into(),
                    place,
                });
            }
        }
        let descend = node == *part
            || matches!(
                node.kind(),
                SyntaxKind::CLASS_TYPE
                    | SyntaxKind::ARRAY_TYPE
                    | SyntaxKind::TYPE_ARG
                    | SyntaxKind::TYPE_ARG_LIST
                    | SyntaxKind::WILDCARD_TYPE
                    | SyntaxKind::TYPE_BOUND
                    | SyntaxKind::TYPE_PARAM
                    | SyntaxKind::PARAM
                    | SyntaxKind::RECORD_COMPONENT
                    | SyntaxKind::SUPER_CLASS
                    | SyntaxKind::EXTENDS_LIST
                    | SyntaxKind::IMPLEMENTS_LIST
            );
        if descend {
            children.clear();
            children.extend(node.children());
            stack.extend(children.drain(..).rev());
        }
    }
}

/// Flatten the `NAME_REF` segments and separating `.` tokens of a `CLASS_TYPE`
/// (including any directly nested qualifier `CLASS_TYPE` such as `Outer<T>.Inner`)
/// in source order without descending into type-argument lists.
fn collect_class_type_segments(
    root: &SyntaxNode,
    names: &mut Vec<SmolStr>,
    segments: &mut Vec<rowan::TextRange>,
    dots: &mut Vec<rowan::TextSize>,
) {
    let mut stack: Vec<SyntaxElement> = vec![SyntaxElement::Node(root.clone())];
    let mut children = Vec::new();
    while let Some(elem) = stack.pop() {
        match elem {
            SyntaxElement::Node(node) if node.kind() == SyntaxKind::CLASS_TYPE => {
                children.clear();
                children.extend(node.children_with_tokens());
                stack.extend(children.drain(..).rev());
            }
            SyntaxElement::Node(name_ref) if name_ref.kind() == SyntaxKind::NAME_REF => {
                if let Some(ident) = name_ref
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                {
                    names.push(SmolStr::new(vlie_parse_queries::identifier_name(ident.text())));
                    segments.push(name_ref.text_range());
                }
            }
            SyntaxElement::Token(tok) if tok.kind() == SyntaxKind::DOT => {
                dots.push(tok.text_range().start());
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use smol_str::SmolStr;
    use vlie_salsa::TestDb;

    use super::java_body_class_signatures;

    #[test]
    fn java_body_class_signatures_preserves_parameterized_outer_qualifier() {
        let source = "\
class Outer<T> {
    class Inner {}
    void m() {
        class Local {
            Outer<String>.Inner f;
        }
    }
}
";
        let (mut db, sf) = TestDb::single_java(source);
        db.seal_workspace();
        let sigs = java_body_class_signatures(db.db(), sf);
        assert_eq!(sigs.len(), 1);
        let paths: Vec<Vec<&str>> = sigs[0]
            .1
            .iter()
            .map(|sig| sig.names.iter().map(SmolStr::as_str).collect())
            .collect();
        assert!(
            paths.contains(&vec!["Outer", "Inner"]),
            "expected Outer.Inner in {paths:?}"
        );
        assert!(
            paths.contains(&vec!["String"]),
            "expected type argument String in {paths:?}"
        );
    }
}
