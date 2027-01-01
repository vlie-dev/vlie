// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared semantic declarations for source references.

use std::sync::Arc;

use rowan::TextRange;
use vlie_core::FileId;
use vlie_item_tree::declaration_nodes;
use vlie_hir_queries::{DefKind, FunctionLoc};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use super::targets::header_parameters;

/// Where a definition is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NavTarget {
    /// The file that declares it.
    pub file: FileId,
    /// The whole declaration.
    pub full_range: TextRange,
    /// The declared name, where the editor puts the cursor.
    pub focus_range: TextRange,
}

/// Whether the identifier `token` spells `name`, in backticks or not.
pub fn names(token: &SyntaxToken, name: &str) -> bool {
    vlie_parse_queries::identifier_name(token.text()) == name
}

/// Whether two identifiers spell one name.
pub fn same_name(a: &SyntaxToken, b: &SyntaxToken) -> bool {
    names(a, vlie_parse_queries::identifier_name(b.text()))
}

/// Every inferable body of `file`, which every request that reads what a
/// name resolves to searches: its functions, constructors, property values,
/// accessors and class initializations at any depth, those of the anonymous
/// and local classes a body declares, its Java field initializers and its
/// annotations' element values (ADR-0766).
pub fn file_bodies<'db>(db: &'db dyn Db, file: SourceFile) -> Vec<FunctionLoc<'db>> {
    let mut out = vlie_hir_queries::file_functions(db, file);
    if file.language(db) == vlie_core::Language::KotlinScript {
        out.push(FunctionLoc::script(db, file.file_id(db)));
    }
    out.extend(vlie_hir_queries::file_field_initializers(db, file));
    out.extend(vlie_hir_queries::file_annotation_bodies(db, file));
    out
}

/// Where each declaration node of `file`'s diet tree lies, in collector
/// order, so the span of `FileAstId` `n` is at index `n`. It holds ranges
/// and kinds and no syntax node, because a node can't cross a query
/// boundary, and [`declaration_node_at`] finds the node again. A lookup by
/// id or by position then walks the file once per revision, where walking
/// it for each lookup made a request over every declaration quadratic
/// (BUG-0906).
#[salsa::tracked(returns(clone))]
pub fn declaration_spans(db: &dyn Db, file: SourceFile) -> Arc<[(TextRange, SyntaxKind)]> {
    let parse = vlie_parse_queries::queries::diet_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    declaration_nodes(&root, file.language(db))
        .iter()
        .map(|node| (node.text_range(), node.kind()))
        .collect()
}

/// The declaration node `span`, one of [`declaration_spans`], names in
/// `root`, the diet tree of the file the span came from.
pub fn declaration_node_at(
    root: &SyntaxNode,
    (range, kind): (TextRange, SyntaxKind),
) -> Option<SyntaxNode> {
    if !root.text_range().contains_range(range) {
        return None;
    }
    let start = match root.covering_element(range) {
        rowan::NodeOrToken::Node(node) => node,
        rowan::NodeOrToken::Token(token) => token.parent()?,
    };
    start
        .ancestors()
        .find(|node| node.kind() == kind && node.text_range() == range)
}

/// The declarator of the Java field at `index` of `declarations`, a file's
/// declaration nodes or their [`declaration_spans`], where `node` is the
/// field's declaration. The fields of one declaration share its node and
/// take neighboring ids. `None` where `node` declares no field.
pub fn field_declarator<T: PartialEq>(
    node: &SyntaxNode,
    declarations: &[T],
    index: usize,
) -> Option<SyntaxNode> {
    if node.kind() != SyntaxKind::FIELD_DECL {
        return None;
    }
    let own = declarations.get(index)?;
    let before = declarations[..index].iter().rev().take_while(|d| *d == own);
    node.children()
        .filter(|child| child.kind() == SyntaxKind::DECLARATOR)
        .nth(before.count())
}

/// The declaration whose own name `token` is, with its location, which names
/// the file that declares `file`'s contents as every declaration's does.
pub fn declaration_named(
    db: &dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<(vlie_declaration_types::SourceLocation, SyntaxNode)> {
    let spans = declaration_spans(db, file);
    let (index, &span) = spans
        .iter()
        .enumerate()
        .filter(|(_, (range, _))| range.contains_range(token.text_range()))
        .min_by_key(|(_, (range, _))| range.len())?;
    let parse = vlie_parse_queries::queries::diet_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let declaration = declaration_node_at(&root, span)?;
    // The declarators of a Java field share its declaration node, and each
    // takes the next id.
    let names_it = |node: &SyntaxNode| {
        header_name(node).is_some_and(|name| name.text_range() == token.text_range())
    };
    let nth = if declaration.kind() == SyntaxKind::FIELD_DECL {
        declaration
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
            .position(|declarator| names_it(&declarator))?
    } else if names_it(&declaration) {
        0
    } else {
        return None;
    };
    let location = vlie_declaration_types::SourceLocation {
        file: vlie_salsa::declaring_file(db, file.file_id(db)),
        ast_id: vlie_item_tree::FileAstId(u32::try_from(index + nth).ok()?),
    };
    Some((location, declaration))
}

/// A member of a local or anonymous class is absent from the file's item tree.
pub(super) fn body_class_member_declared_here<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let declaration = token.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::METHOD_DECL
                | SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_PROPERTY_DECL
                | SyntaxKind::DECLARATOR
                | SyntaxKind::KT_CLASS_PARAM
        )
    })?;
    let body = match declaration.kind() {
        SyntaxKind::DECLARATOR => {
            let field = declaration.parent()?;
            if field.kind() != SyntaxKind::FIELD_DECL {
                return None;
            }
            field.parent()?
        }
        SyntaxKind::KT_CLASS_PARAM => {
            let ctor = declaration
                .ancestors()
                .find(|n| n.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR)?;
            ctor.parent()?
        }
        _ => declaration.parent()?,
    };
    let in_class_body = matches!(
        body.kind(),
        SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY | SyntaxKind::KT_CLASS_BODY
    );
    let in_local_header =
        declaration.kind() == SyntaxKind::KT_CLASS_PARAM && is_type_declaration(body.kind());
    if (!in_class_body && !in_local_header)
        || header_name(&declaration)?.text_range() != token.text_range()
    {
        return None;
    }
    let owner = crate::body_classes::enclosing_body_class_at(db, file, token.text_range().start())?;
    let (_, members) = crate::body_classes::body_class_members(db, owner)?;
    let (index, _) = members
        .into_iter()
        .find(|(_, node)| node.text_range() == declaration.text_range())?;
    let member = vlie_hir_queries::MemberId::new(owner, index);
    Some(match declaration.kind() {
        SyntaxKind::KT_PROPERTY_DECL | SyntaxKind::KT_CLASS_PARAM => DefKind::Property(member),
        SyntaxKind::DECLARATOR => DefKind::Field(member),
        _ => DefKind::Function(member),
    })
}

/// The type or member declaration whose own name `token` is. A Kotlin
/// top-level function or property is a member of its file's facade class
/// (SPC-0600).
pub fn declared_here<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    if let Some(member) = header_parameter_declared_here(db, file, token) {
        return Some(member);
    }
    let (location, declaration) = declaration_named(db, file, token)?;
    declared_at(db, file, &location, &declaration)
}

/// The type or member the node `declaration`, whose location is `location`,
/// declares.
pub fn declared_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    location: &vlie_declaration_types::SourceLocation,
    declaration: &SyntaxNode,
) -> Option<DefKind<'db>> {
    let declares = |found: Option<vlie_declaration_types::SourceLocation>| found.as_ref() == Some(location);
    let view = symbol_view(db, file);
    if is_type_declaration(declaration.kind()) {
        let tid = source_type(db, file, declaration)?;
        return declares(type_decl(db, view, tid).source_location(db))
            .then_some(DefKind::Type(tid));
    }
    if declaration.kind() == SyntaxKind::KT_TYPEALIAS_DECL {
        let owner = declaration
            .ancestors()
            .skip(1)
            .find(|node| is_type_declaration(node.kind()));
        let owner = match owner {
            Some(class) => Some(source_type(db, file, &class)?),
            None => None,
        };
        return vlie_declarations_kotlin::source_alias_at(db, location.file, owner, location.ast_id)
            .map(DefKind::TypeAlias);
    }
    let class = declaration
        .ancestors()
        .skip(1)
        .find(|n| is_type_declaration(n.kind()));
    let owner = match class {
        Some(class) => source_type(db, file, &class)?,
        None => vlie_declaration_index::source_facade(db, file)?,
    };
    let members = type_decl(db, view, owner).members(db);
    let member = members
        .iter()
        .find(|m| declares(m.source_location.clone()))?;
    Some(crate::symbol::member_symbol(owner, member))
}

/// The member a header parameter declares, when `token` is its name: a
/// record component's field, which stands for the component as its accessor
/// and canonical parameter do (JLS 8.10.3), or the property of a Kotlin
/// primary constructor's `val` or `var` parameter. Neither has a declaration
/// node of its own.
pub(super) fn header_parameter_declared_here<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let parameter = token.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::RECORD_COMPONENT | SyntaxKind::KT_CLASS_PARAM
        )
    })?;
    if header_name(&parameter)?.text_range() != token.text_range() {
        return None;
    }
    let class = parameter
        .ancestors()
        .find(|n| is_type_declaration(n.kind()))?;
    if !header_parameters(&class).any(|p| p == parameter) {
        return None;
    }
    let owner = source_type(db, file, &class)?;
    let members = type_decl(db, symbol_view(db, file), owner).members(db);
    let member = members.iter().find(|m| {
        names(token, m.name.as_str())
            && matches!(
                m.kind,
                vlie_declaration_types::MemberDeclKind::Field { .. } | vlie_declaration_types::MemberDeclKind::Property { .. }
            )
    })?;
    let id = vlie_hir_queries::MemberId {
        owner,
        index: member.member_index,
    };
    Some(match member.kind {
        vlie_declaration_types::MemberDeclKind::Property { .. } => DefKind::Property(id),
        _ => DefKind::Field(id),
    })
}

pub fn is_type_declaration(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
    )
}

/// The type a class declaration of `file` declares, named by the file's
/// package and the names of the classes around it.
pub fn source_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    declaration: &SyntaxNode,
) -> Option<TypeId<'db>> {
    let mut class_path: Vec<smol_str::SmolStr> = declaration
        .ancestors()
        .filter(|n| is_type_declaration(n.kind()))
        .map(|n| type_name(&n))
        .collect::<Option<_>>()?;
    class_path.reverse();
    let fqn = vlie_salsa::FqName::new(file_package(db, file), class_path.into_boxed_slice());
    Some(TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Source(file.file_id(db)),
        fqn,
    ))
}

/// The name a type declaration declares: its own, or `Companion` for a
/// Kotlin companion object declared without one, the name Kotlin and the
/// item tree give it.
pub fn type_name(declaration: &SyntaxNode) -> Option<smol_str::SmolStr> {
    if let Some(name) = declaration
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::NAME | SyntaxKind::KT_NAME))
        .and_then(|name| {
            name.children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|token| token.kind() == SyntaxKind::IDENT)
        })
    {
        return Some(vlie_parse_queries::identifier_name(name.text()).into());
    }
    let companion = declaration.kind() == SyntaxKind::KT_OBJECT_DECL
        && declaration
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .flat_map(|list| list.children_with_tokens())
            .filter_map(rowan::NodeOrToken::into_token)
            .any(|t| t.text() == "companion");
    companion.then(|| "Companion".into())
}

/// The package `file` declares, dotted.
pub fn file_package(db: &dyn Db, file: SourceFile) -> smol_str::SmolStr {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    match &tree.package {
        Some(package) => package
            .segments()
            .iter()
            .map(|name| name.as_str())
            .collect::<Vec<_>>()
            .join(".")
            .into(),
        None => smol_str::SmolStr::default(),
    }
}

/// The declaration of `tid` as `view` reads it: a request about a document
/// reads a library class as that document's compilation does, whose copy
/// its member indices count (ADR-0620), and a request no document makes
/// reads [`vlie_declaration_index::ClassViewKey::POOL`].
pub fn type_decl<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> std::sync::Arc<vlie_declaration_index::TypeDecl> {
    vlie_declaration_index::type_decl_in(db, view, tid)
}

/// The view `file`'s own analysis reads in (ADR-0620, ADR-0679): its
/// compilation's library copies, and Kotlin source through its JVM
/// projection when `file` is Java. What inference resolved in `file`, and
/// the members a completion in it lists, have member indices of this view.
pub fn view_of(db: &dyn Db, file: SourceFile) -> vlie_declaration_index::ClassViewKey<'_> {
    vlie_declaration_index::ClassViewKey::of_file(db, file.file_id(db))
}

/// The view a request about `file` reads a symbol in: its compilation's
/// library copies, with each source file as its language declares it.
/// Editor features use this view for symbols normalized to their declared
/// form, including Kotlin members resolved through their JVM projections.
pub fn symbol_view(db: &dyn Db, file: SourceFile) -> vlie_declaration_index::ClassViewKey<'_> {
    view_of(db, file).declared()
}

/// The name a declaration declares: the token of its own `NAME` node, or
/// else its first identifier outside its type references, annotations and
/// body. The `NAME` node comes first because the parser keeps a contextual
/// keyword such as `record` as an identifier ahead of the name.
pub fn header_name(node: &SyntaxNode) -> Option<SyntaxToken> {
    if let Some(name) = node.children().find(|c| c.kind() == SyntaxKind::NAME) {
        return name
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| !t.kind().is_trivia());
    }
    let mut walk = node.preorder_with_tokens();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(child) if child != *node => {
                if matches!(
                    child.kind(),
                    SyntaxKind::BLOCK
                        | SyntaxKind::BLOCK_STUB
                        | SyntaxKind::KT_BLOCK
                        | SyntaxKind::CLASS_BODY
                        | SyntaxKind::ENUM_BODY
                        | SyntaxKind::KT_CLASS_BODY
                        | SyntaxKind::CLASS_TYPE
                        | SyntaxKind::PRIMITIVE_TYPE
                        | SyntaxKind::ARRAY_TYPE
                        | SyntaxKind::KT_USER_TYPE
                        | SyntaxKind::KT_MODIFIER_LIST
                        | SyntaxKind::MODIFIER_LIST
                        | SyntaxKind::KT_ANNOTATION
                        | SyntaxKind::ANNOTATION
                        // `<T> void take()` and `fun <T> put()` declare
                        // their type parameters before the name.
                        | SyntaxKind::TYPE_PARAM_LIST
                        | SyntaxKind::KT_TYPE_PARAM_LIST
                        // A parameter is named after its declaration, and a
                        // constructor that has no name of its own would
                        // otherwise take its first parameter's.
                        | SyntaxKind::PARAM_LIST
                        | SyntaxKind::KT_PARAM_LIST
                        | SyntaxKind::KT_CLASS_PARAM_LIST
                        | SyntaxKind::KT_CONTEXT_RECEIVER_LIST
                ) {
                    walk.skip_subtree();
                }
            }
            rowan::NodeOrToken::Token(token) if token.kind() == SyntaxKind::IDENT => {
                return Some(token);
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The word `context` and the names of the parameters after it name no
    /// declaration.
    #[test]
    fn a_declaration_with_context_parameters_has_its_own_name() {
        let text = "class C {\ncontext(a: String) fun put() {}\n\
                    context(a: String) val size: Int get() = 1 }";
        let (db, file) = vlie_salsa::TestDb::single_kotlin(text);
        let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
        let names: Vec<_> = root
            .descendants()
            .filter(|node| {
                matches!(
                    node.kind(),
                    SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
                )
            })
            .filter_map(|node| Some(header_name(&node)?.text().to_owned()))
            .collect();
        assert_eq!(names, ["put", "size"]);
    }

    #[test]
    fn declaration_node_at_returns_none_for_out_of_bounds_range() {
        let (db, file) = vlie_salsa::TestDb::single_java("class A {}");
        let root = vlie_parse_queries::queries::diet_cst(db.db(), file).cst();
        let past_end = TextRange::new(rowan::TextSize::from(50), rowan::TextSize::from(60));
        assert!(declaration_node_at(&root, (past_end, SyntaxKind::CLASS_DECL)).is_none());
    }
}
