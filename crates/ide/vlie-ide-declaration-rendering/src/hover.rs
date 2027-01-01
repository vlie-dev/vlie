// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Hover and signature help (SPC-0310).
//!
//! Hover shows the declaration the name at the cursor names: a source
//! declaration's own header, as its file spells it, with its annotations,
//! body and initializer left out; a library member's name and parameter
//! types; and a local's inferred type. Below it come the qualified name of
//! what holds it and the doc comment, rendered as CommonMark (REQ-8768).

mod documentation;
mod plain_text;

pub use plain_text::markdown_to_plain_text;

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_item_tree::FileAstId;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

use vlie_declaration_index::ClassViewKey;

use crate::navigation::{def_location, symbol_at, symbol_view, type_decl, use_at};
use crate::render::{kotlin_identifier, library_signature};
#[cfg(feature = "test-utils")]
pub use documentation::take_documentation_work;
use documentation::{DocLinks, documentation};
pub use documentation::{doc_token, node_documentation};

/// What hover shows for one name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HoverResult {
    /// The content, as CommonMark.
    pub markdown: String,
    /// The hovered name (REQ-1368).
    pub range: TextRange,
}

/// The hover for the name at `offset`, or `None` when it names nothing.
/// Documentation references show as code.
pub fn hover(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Option<HoverResult> {
    hover_linked(db, file, offset, None)
}

/// Where a documentation link of a hover leads, as the text of its Markdown
/// target, or `None` for a destination the client cannot open.
pub type LinkUri<'a> = &'a dyn Fn(&crate::navigation::Destination) -> Option<String>;

/// The hover for the name at `offset`, with each documentation reference
/// that resolves, a Javadoc `{@link}`, `{@linkplain}` or `@see` and a KDoc
/// `[name]`, a Markdown link to its declaration through `uri` (REQ-9843).
pub fn hover_linked(
    db: &VlieDatabase,
    file: SourceFile,
    offset: TextSize,
    uri: Option<LinkUri<'_>>,
) -> Option<HoverResult> {
    let level = db.availability();
    if level == AvailabilityLevel::Lexical {
        return None;
    }
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let token = use_at(&root, offset)?;
    if level == AvailabilityLevel::OpenFilesParsed {
        let (_, node) = crate::navigation::declaration_named(db, file, &token)?;
        let links = DocLinks::new(db, file, &node, uri);
        let declarator = node
            .children()
            .filter(|child| child.kind() == SyntaxKind::DECLARATOR)
            .find(|child| child.text_range().contains_range(token.text_range()));
        return Some(rendered(
            &header_text(&node, declarator.as_ref()),
            file.language(db),
            None,
            documentation(&node, file.language(db), links.as_ref()),
            token.text_range(),
        ));
    }
    let symbol = symbol_at(db, file, offset)?;
    let hovered_kotlin = file.language(db) != Language::Java;
    let (signature, language, detail, doc): (_, _, Option<String>, Option<String>) = match &symbol {
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir_queries::function_body(db, *body_owner);
            let binding_data = &body.body.bindings[*binding];
            let ty = if level == AvailabilityLevel::FullyParsed {
                written_type(&token)?
            } else {
                local_type(db, &symbol, file, token.text_range()).unwrap_or_else(|| "?".to_owned())
            };
            let signature = if hovered_kotlin {
                let keyword = if binding_data.is_mutable {
                    "var"
                } else {
                    "val"
                };
                let name = kotlin_identifier(binding_data.name.as_str());
                format!("{keyword} {name}: {ty}")
            } else {
                format!("{ty} {}", binding_data.name)
            };
            (signature, file.language(db), None, None)
        }
        _ => {
            if level < AvailabilityLevel::FullSemantic
                && crate::navigation::def_target(db, &symbol).is_none()
            {
                return None;
            }
            return declaration_hover_with_projection(
                db,
                symbol_view(db, file),
                &symbol,
                file.language(db),
                token.text_range(),
                uri,
                if hovered_kotlin || !is_kotlin_source_member(db, &symbol) {
                    None
                } else {
                    crate::navigation::projected_in_body(db, file, &token)
                        .or_else(|| crate::navigation::imported_member(db, file, &token, true))
                        .map(|raw| (crate::navigation::view_of(db, file), raw))
                },
            );
        }
    };
    Some(rendered(
        &signature,
        language,
        detail,
        doc,
        token.text_range(),
    ))
}

/// The hover of the type or member `symbol` itself, as it shows where it is
/// declared, for a caller that has a declaration and no name in a file.
pub fn symbol_hover(db: &dyn Db, symbol: &DefKind<'_>) -> Option<HoverResult> {
    let language = match crate::navigation::destination(db, None, symbol)? {
        crate::navigation::Destination::Workspace(nav) => db.lookup_file(nav.file)?.language(db),
        crate::navigation::Destination::Library(nav) => nav.document.language,
    };
    declaration_hover(
        db,
        ClassViewKey::POOL,
        symbol,
        language,
        TextRange::default(),
        None,
    )
}

/// Only a declaration's own type is useful before body inference. In Java
/// the statement owns the type shared by all its declarators.
fn written_type(token: &SyntaxToken) -> Option<String> {
    let declaration = token.parent_ancestors().find(|node| {
        matches!(
            node.kind(),
            SyntaxKind::PARAM
                | SyntaxKind::KT_PARAM
                | SyntaxKind::KT_PROPERTY_DECL
                | SyntaxKind::DECLARATOR
        )
    })?;
    let owner = if declaration.kind() == SyntaxKind::DECLARATOR {
        declaration.parent()?
    } else {
        declaration.clone()
    };
    let ty = owner.children().find(|node| {
        matches!(
            node.kind(),
            SyntaxKind::PRIMITIVE_TYPE
                | SyntaxKind::CLASS_TYPE
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::KT_USER_TYPE
                | SyntaxKind::KT_NULLABLE_TYPE
                | SyntaxKind::KT_FUNCTION_TYPE
        )
    })?;
    let text = ty.text().to_string();
    let text = text.trim();
    if text == "var" {
        return None;
    }
    // Java lets each declarator, and a parameter, add dimensions after its
    // name, as `int a[], b` does: they belong to that variable alone.
    let dimensions = declaration
        .children()
        .filter(|node| node.kind() == SyntaxKind::DIMENSIONS)
        .flat_map(|node| node.children_with_tokens())
        .filter(|element| element.kind() == SyntaxKind::L_BRACKET)
        .count();
    let mut written = format!("{text}{}", "[]".repeat(dimensions));
    if declaration
        .children_with_tokens()
        .any(|element| element.kind() == SyntaxKind::ELLIPSIS)
    {
        written.push_str("...");
    }
    Some(written)
}

fn is_kotlin_source_member(db: &dyn Db, symbol: &DefKind<'_>) -> bool {
    let (DefKind::Function(member)
    | DefKind::Field(member)
    | DefKind::Property(member)
    | DefKind::Constructor(member)) = symbol
    else {
        return false;
    };
    match member.owner.origin(db) {
        vlie_salsa::DeclOrigin::Source(file) => db
            .lookup_file(file)
            .is_some_and(|file| file.language(db) != Language::Java),
        _ => false,
    }
}

/// The documentation of the type or member `symbol` as a document in the
/// `hovered` language shows it, which a completion item resolves lazily
/// (SPC-0300): a source declaration's header and comment, or a library
/// member's signature, from the copy of a library class `view` reads, the
/// one whose members `symbol`'s index counts (ADR-0620).
pub fn symbol_documentation<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    hovered: Language,
) -> Option<String> {
    declaration_hover(db, view, symbol, hovered, TextRange::default(), None)
        .map(|found| found.markdown)
}

/// The hover for the type or member `symbol`, named at `range` in a
/// document in the `hovered` language: a source declaration's own header,
/// or a library member's signature in the hovered language, read from the
/// copy `view` reads.
pub fn declaration_hover<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    hovered: Language,
    range: TextRange,
    uri: Option<LinkUri<'_>>,
) -> Option<HoverResult> {
    declaration_hover_with_projection(db, view, symbol, hovered, range, uri, None)
}

fn declaration_hover_with_projection<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    hovered: Language,
    range: TextRange,
    uri: Option<LinkUri<'_>>,
    projection: Option<(ClassViewKey<'db>, DefKind<'db>)>,
) -> Option<HoverResult> {
    match symbol {
        DefKind::Package(name) => {
            return Some(rendered(
                &format!("package {}", name.text(db)),
                hovered,
                None,
                None,
                range,
            ));
        }
        DefKind::TypeParam { owner, index } => {
            let text = if let Some(target) = crate::navigation::def_target(db, symbol) {
                let file = db.lookup_file(target.file)?;
                file.content(db)
                    .get(
                        usize::from(target.full_range.start())
                            ..usize::from(target.full_range.end()),
                    )?
                    .to_owned()
            } else {
                type_decl(db, view, *owner)
                    .type_params(db)
                    .get(usize::from(*index))?
                    .name
                    .to_string()
            };
            return Some(rendered(
                &text,
                hovered,
                Some(owner.fqn(db).class_path.join(".")),
                None,
                range,
            ));
        }
        DefKind::Local { .. } => return None,
        _ => {}
    }
    let detail = container(db, view, symbol, hovered);
    let (signature, language, doc) = match declared_node(db, symbol) {
        Some((node, declarator, language)) => {
            let links = def_location(db, symbol)
                .and_then(|location| db.lookup_file(location.file))
                .and_then(|file| DocLinks::new(db, file, &node, uri));
            // Links depend on the client's targets, so only the plain text
            // comes from the shared query.
            let doc = match &links {
                Some(links) => documentation(&node, language, Some(links)),
                None => source_documentation(db, symbol)
                    .map(|doc| doc.to_string())
                    .or_else(|| documentation(&node, language, None)),
            };
            if (language == Language::Java) != (hovered == Language::Java) {
                (
                    if let Some((projected_view, projected)) = projection {
                        library_signature(db, projected_view, &projected, false)?
                    } else {
                        library_signature(db, view, symbol, hovered != Language::Java)?
                    },
                    hovered,
                    doc,
                )
            } else {
                (header_text(&node, declarator.as_ref()), language, doc)
            }
        }
        None => (
            library_signature(db, view, symbol, hovered != Language::Java)?,
            hovered,
            crate::library::library_documentation(db, view, symbol),
        ),
    };
    Some(rendered(&signature, language, detail, doc, range))
}

/// The hover's Markdown: the signature fenced in its language, then the
/// container in italics and the documentation.
fn rendered(
    signature: &str,
    language: Language,
    detail: Option<String>,
    doc: Option<String>,
    range: TextRange,
) -> HoverResult {
    let fence = if language == Language::Java {
        "java"
    } else {
        "kotlin"
    };
    let mut markdown = format!("```{fence}\n{signature}\n```");
    if let Some(detail) = detail {
        markdown.push_str(&format!("\n\n*{detail}*"));
    }
    if let Some(doc) = doc.filter(|d| !d.is_empty()) {
        markdown.push_str("\n\n---\n\n");
        markdown.push_str(&doc);
    }
    HoverResult { markdown, range }
}

/// Only a narrowing at this Kotlin use can replace the declaration type.
/// Java use sites undergo capture conversion even without a narrowing.
fn local_type(
    db: &dyn Db,
    symbol: &DefKind<'_>,
    file: SourceFile,
    range: TextRange,
) -> Option<String> {
    let DefKind::Local {
        body_owner,
        binding,
    } = symbol
    else {
        return None;
    };
    let inference = vlie_inference_bodies::inference(db, *body_owner);
    let mut ty = *inference.binding_types.get(*binding)?;
    if file.language(db) != Language::Java {
        let body = vlie_hir_queries::function_body(db, *body_owner);
        let body_base = vlie_hir_queries::body_base_offset(db, *body_owner);
        if let Some(narrowed) = body
            .source_map
            .expr_sources()
            .filter(|(ptr, _)| ptr.file_range(body_base).contains_range(range))
            .find_map(|(_, &id)| {
                let resolved = inference.path_resolutions.get(id)?;
                (resolved.kind == *symbol)
                    .then(|| inference.expr_types.get(id))
                    .flatten()
            })
            && narrowed != ty
            && !matches!(narrowed.kind(db), vlie_type_model::TypeKind::Error)
            && vlie_inference_bodies::SubtypeChecker::new(db, crate::navigation::view_of(db, file))
                .is_subtype(narrowed, ty)
        {
            ty = narrowed;
        }
    }
    let printer = vlie_inference_bodies::TypePrinter::new(db)
        .with_kotlin_style(file.language(db) != Language::Java);
    Some(printer.display_type(ty))
}

/// The declaration node of a source type or member, the declarator that is a
/// field's own where a Java declaration declares several, and the language of
/// the file.
fn declared_node(
    db: &dyn Db,
    symbol: &DefKind<'_>,
) -> Option<(SyntaxNode, Option<SyntaxNode>, Language)> {
    if let DefKind::Function(member) | DefKind::Property(member) = symbol
        && let Some((file, node)) = crate::navigation::anonymous_member_node(db, *member)
    {
        return Some((node, None, db.lookup_file(file)?.language(db)));
    }
    let location = def_location(db, symbol)?;
    let source = db.lookup_file(location.file)?;
    let parse = vlie_parse_queries::queries::diet_cst(db, source);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_item_tree::declaration_nodes(&root, source.language(db));
    let index = location.ast_id.0 as usize;
    let node = nodes.get(index)?.clone();
    let declarator = crate::navigation::field_declarator(&node, &nodes, index);
    Some((node, declarator, source.language(db)))
}

/// The documentation of the source declaration of `symbol`, from the
/// shared [`doc_comment`] query.
pub fn source_documentation(db: &dyn Db, symbol: &DefKind<'_>) -> Option<Arc<str>> {
    let location = def_location(db, symbol)?;
    let source = db.lookup_file(location.file)?;
    doc_comment(db, source, location.ast_id)
}

/// The qualified name of what holds the declaration: the type for a
/// member, the package for a top-level type.
fn container<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    language: Language,
) -> Option<String> {
    if let DefKind::TypeAlias(loc) = symbol {
        let owner = match loc {
            vlie_declaration_index::TypeAliasLoc::Member { owner, .. } => Some(*owner),
            vlie_declaration_index::TypeAliasLoc::Library { facade, .. }
                if !type_decl(db, view, *facade).is_kotlin_file_facade(db) =>
            {
                Some(*facade)
            }
            _ => None,
        };
        let name = match owner {
            Some(owner) => {
                let fqn = owner.fqn(db);
                let path = fqn.class_path.join(".");
                if fqn.package.is_empty() {
                    path
                } else {
                    format!("{}.{path}", fqn.package)
                }
            }
            None => vlie_extension_declarations::alias_declaration(db, view, *loc)?
                .package
                .to_string(),
        };
        return (!name.is_empty()).then_some(name);
    }
    let (tid, own) = match symbol {
        DefKind::Type(tid) => (*tid, true),
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => (m.owner, false),
        _ => return None,
    };
    let fqn = tid.fqn(db);
    let declaration = type_decl(db, view, tid);
    if language != Language::Java && declaration.is_kotlin_file_facade(db) {
        let package = declaration
            .kotlin_class_info()
            .and_then(|info| info.package_name.as_deref())
            .unwrap_or(&fqn.package);
        return (!package.is_empty()).then(|| package.to_owned());
    }
    let path: &[smol_str::SmolStr] = if own {
        fqn.class_path.split_last().map_or(&[], |(_, outer)| outer)
    } else {
        &fqn.class_path
    };
    let mut out = fqn.package.to_string();
    for segment in path {
        if !out.is_empty() {
            out.push('.');
        }
        out.push_str(segment);
    }
    (!out.is_empty()).then_some(out)
}

/// A declaration's header as its file spells it: its modifiers, name, type
/// and parameters, with annotations and comments left out and every run of
/// whitespace one space, stopping at the body or an initializer. Of a Java
/// declaration of several fields it is the header of `declarator`'s alone.
fn header_text(node: &SyntaxNode, declarator: Option<&SyntaxNode>) -> String {
    let mut out = if node.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR
        && crate::navigation::header_name(node).is_none()
    {
        node.parent()
            .and_then(|class| crate::navigation::header_name(&class))
            .map_or_else(String::new, |name| name.text().to_owned())
    } else {
        String::new()
    };
    let mut space = false;
    let mut before = None;
    let mut walk = node.preorder_with_tokens();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(child) if child != *node => {
                let other = child.kind() == SyntaxKind::DECLARATOR
                    && declarator.is_some_and(|own| *own != child);
                if is_body(child.kind()) {
                    break;
                }
                if other || is_annotation(child.kind()) {
                    walk.skip_subtree();
                    space = true;
                }
            }
            rowan::NodeOrToken::Token(token) => {
                let separator = declarator.is_some()
                    && token.kind() == SyntaxKind::COMMA
                    && token.parent().as_ref() == Some(node);
                if token.kind().is_trivia() || separator {
                    space = true;
                    continue;
                }
                // `int x = 1` and Kotlin's `fun f() = 1` end at the `=`,
                // which may sit in a node of the body, though not a
                // parameter's default value.
                if token.text() == "="
                    && node.kind() != SyntaxKind::KT_TYPEALIAS_DECL
                    && !in_parameters(&token, node)
                {
                    break;
                }
                if space && !out.is_empty() && !hugs(before, &token) {
                    out.push(' ');
                }
                space = false;
                out.push_str(token.text());
                before = Some(token.kind());
            }
            rowan::NodeOrToken::Node(_) => {}
        }
    }
    // An enum entry's node holds the comma that separates it from the next.
    out.trim_end_matches([';', ',', ' ']).to_owned()
}

fn is_annotation(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::ANNOTATION | SyntaxKind::KT_ANNOTATION)
}

/// Whether `token` sits in a parameter or argument list of `node`, where an
/// `=` starts a default value or names an argument, as in an enum entry's
/// `RED(rgb = 1)` or a supertype call's `Base(x = 1)`, and not a body.
fn in_parameters(token: &SyntaxToken, node: &SyntaxNode) -> bool {
    token
        .parent_ancestors()
        .take_while(|ancestor| ancestor != node)
        .any(|ancestor| is_argument_list(ancestor.kind()))
}

fn is_argument_list(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PARAM_LIST
            | SyntaxKind::KT_PARAM_LIST
            | SyntaxKind::KT_CLASS_PARAM_LIST
            | SyntaxKind::ARG_LIST
            | SyntaxKind::KT_VALUE_ARG_LIST
    )
}

/// Whether a header ends where a node of `kind` starts: at a body, and at a
/// property's accessor or delegate, which hold code as well.
fn is_body(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BLOCK
            | SyntaxKind::BLOCK_STUB
            | SyntaxKind::KT_BLOCK
            | SyntaxKind::CLASS_BODY
            | SyntaxKind::ENUM_BODY
            | SyntaxKind::KT_CLASS_BODY
            | SyntaxKind::KT_GETTER
            | SyntaxKind::KT_SETTER
            | SyntaxKind::KT_PROPERTY_DELEGATE
    )
}

/// Whether `next` joins the token of kind `before` with no space: after an
/// opening bracket or a dot, and before a closing bracket, a comma, a dot, a
/// list of parameters or arguments, and a list of types that belongs to the
/// name before it. A function type's `(` and the `<` of a callable's own
/// type parameters stand apart from the word before them.
fn hugs(before: Option<SyntaxKind>, next: &SyntaxToken) -> bool {
    use SyntaxKind as K;
    if matches!(
        before,
        Some(K::DOT | K::L_PAREN | K::LT | K::L_BRACKET | K::AT)
    ) {
        return true;
    }
    let parent = next.parent();
    match next.text() {
        "(" => parent.is_some_and(|list| {
            is_argument_list(list.kind())
                && list
                    .parent()
                    .is_none_or(|owner| owner.kind() != K::KT_FUNCTION_TYPE)
        }),
        "<" => before == Some(K::IDENT),
        ")" | ">" | "]" | "[" | "," | "." | "..." | "?" | "?." => true,
        _ => false,
    }
}

/// The documentation of the source declaration `ast_id` of `file`, as
/// CommonMark, which hover, completion resolve and signature help share.
/// It reads the file's diet tree, whose leading trivia keeps the comment,
/// and not `ItemTree`, so a comment edit never invalidates a declaration
/// query.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn doc_comment(db: &dyn Db, file: SourceFile, ast_id: FileAstId) -> Option<Arc<str>> {
    let parse = vlie_parse_queries::queries::diet_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_item_tree::declaration_nodes(&root, file.language(db));
    let markdown = node_documentation(nodes.get(ast_id.0 as usize)?, file.language(db))?;
    Some(Arc::from(markdown))
}

/// Keep at most `cap` declarations' documentation.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    doc_comment::set_lru_capacity(db, cap);
}
