// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Hover and signature help (SPC-0310).
//!
//! Hover shows the declaration the name at the cursor names: a source
//! declaration's own header, as its file spells it, with its annotations,
//! body and initializer left out; a library member's name and parameter
//! types; and a local's inferred type. Below it come the qualified name of
//! what holds it and the doc comment, rendered as CommonMark (REQ-8768).

mod plain_text;

pub use plain_text::markdown_to_plain_text;

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use vlie_common::{Language, SyntaxKind};
use vlie_def::FileAstId;
use vlie_hir::DefKind;
use vlie_parser::doc_comment::AttachedComment;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

use vlie_def::ClassViewKey;

use crate::navigation::{def_location, symbol_at, symbol_view, type_decl, use_at};
use crate::render::library_signature;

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
pub fn hover(db: &dyn Db, file: SourceFile, offset: TextSize) -> Option<HoverResult> {
    hover_linked(db, file, offset, None)
}

/// Where a documentation link of a hover leads, as the text of its Markdown
/// target, or `None` for a destination the client cannot open.
pub type LinkUri<'a> = &'a dyn Fn(&crate::navigation::Destination) -> Option<String>;

/// The hover for the name at `offset`, with each documentation reference
/// that resolves, a Javadoc `{@link}`, `{@linkplain}` or `@see` and a KDoc
/// `[name]`, a Markdown link to its declaration through `uri` (REQ-9843).
pub fn hover_linked(
    db: &dyn Db,
    file: SourceFile,
    offset: TextSize,
    uri: Option<LinkUri<'_>>,
) -> Option<HoverResult> {
    let level = db.availability();
    if level == AvailabilityLevel::Lexical {
        return None;
    }
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let token = use_at(&root, offset)?;
    if level == AvailabilityLevel::OpenFilesParsed {
        let (_, node) = crate::navigation::declaration_named(db, file, &token)?;
        let links = DocLinks::new(db, file, &node, uri);
        return Some(rendered(
            &header_text(&node),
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
            let body = vlie_hir::function_body(db, *body_owner);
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
                format!("{keyword} {}: {ty}", binding_data.name)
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
pub(crate) fn declaration_hover<'db>(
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
    let (signature, language, doc) = match source_declaration(db, symbol) {
        Some((node, language)) => {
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
                (header_text(&node), language, doc)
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
    let inference = vlie_infer::inference(db, *body_owner);
    let mut ty = *inference.binding_types.get(*binding)?;
    if file.language(db) != Language::Java {
        let body = vlie_hir::function_body(db, *body_owner);
        let body_base = vlie_hir::body_base_offset(db, *body_owner);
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
            && !matches!(narrowed.kind(db), vlie_types::TypeKind::Error)
            && vlie_infer::SubtypeChecker::new(db, crate::navigation::view_of(db, file))
                .is_subtype(narrowed, ty)
        {
            ty = narrowed;
        }
    }
    let printer =
        vlie_infer::TypePrinter::new(db).with_kotlin_style(file.language(db) != Language::Java);
    Some(printer.display_type(ty))
}

/// The declaration node of a source type or member, and its file's
/// language.
pub(crate) fn source_declaration(
    db: &dyn Db,
    symbol: &DefKind<'_>,
) -> Option<(SyntaxNode, Language)> {
    if let DefKind::Function(member) | DefKind::Property(member) = symbol
        && let Some((file, node)) = crate::navigation::anonymous_member_node(db, *member)
    {
        return Some((node, db.lookup_file(file)?.language(db)));
    }
    let location = def_location(db, symbol)?;
    let source = db.lookup_file(location.file)?;
    let parse = vlie_parser::queries::expanded_cst(db, source);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_def::declaration_nodes(&root, source.language(db));
    Some((
        nodes.get(location.ast_id.0 as usize)?.clone(),
        source.language(db),
    ))
}

/// The documentation of the source declaration of `symbol`, from the
/// shared [`doc_comment`] query.
pub(crate) fn source_documentation(db: &dyn Db, symbol: &DefKind<'_>) -> Option<Arc<str>> {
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
            vlie_def::TypeAliasLoc::Member { owner, .. } => Some(*owner),
            vlie_def::TypeAliasLoc::Library { facade, .. }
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
            None => vlie_def::alias_declaration(db, view, *loc)?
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
/// whitespace one space, stopping at the body or an initializer.
fn header_text(node: &SyntaxNode) -> String {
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
    let mut walk = node.preorder_with_tokens();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(child) if child != *node => {
                if is_body(child.kind()) {
                    break;
                }
                if matches!(
                    child.kind(),
                    SyntaxKind::ANNOTATION | SyntaxKind::KT_ANNOTATION
                ) {
                    walk.skip_subtree();
                    space = true;
                }
            }
            rowan::NodeOrToken::Token(token) => {
                if token.kind().is_trivia() {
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
                if space && !out.is_empty() && !hugs(&out, token.text()) {
                    out.push(' ');
                }
                space = false;
                out.push_str(token.text());
            }
            rowan::NodeOrToken::Node(_) => {}
        }
    }
    // An enum entry's node holds the comma that separates it from the next.
    out.trim_end_matches([';', ',', ' ']).to_owned()
}

/// Whether `token` sits in a parameter or argument list of `node`, where an
/// `=` starts a default value or names an argument, as in an enum entry's
/// `RED(rgb = 1)` or a supertype call's `Base(x = 1)`, and not a body.
fn in_parameters(token: &SyntaxToken, node: &SyntaxNode) -> bool {
    token
        .parent_ancestors()
        .take_while(|ancestor| ancestor != node)
        .any(|ancestor| {
            matches!(
                ancestor.kind(),
                SyntaxKind::PARAM_LIST
                    | SyntaxKind::KT_PARAM_LIST
                    | SyntaxKind::KT_CLASS_PARAM_LIST
                    | SyntaxKind::ARG_LIST
                    | SyntaxKind::KT_VALUE_ARG_LIST
            )
        })
}

fn is_body(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::BLOCK
            | SyntaxKind::BLOCK_STUB
            | SyntaxKind::KT_BLOCK
            | SyntaxKind::CLASS_BODY
            | SyntaxKind::ENUM_BODY
            | SyntaxKind::KT_CLASS_BODY
    )
}

/// Whether `next` joins the text before it with no space: after an opening
/// bracket or a dot, and before a closing bracket, comma or dot.
fn hugs(before: &str, next: &str) -> bool {
    // A vararg's `...` is followed by a space; a member access's `.` isn't.
    let dot = before.ends_with('.') && !before.ends_with("...");
    dot || before.ends_with(['(', '<', '[', '@'])
        || next.starts_with([')', '>', ']', ',', '.', '(', '<', '[', ':'])
            && !next.starts_with("::")
            && next != ":"
}

/// The doc comment `node` takes: the `/** */` or `///` comment javac
/// attaches to it, or a doc comment just before it.
fn documenting_comment(node: &SyntaxNode, language: Language) -> Option<AttachedComment> {
    // Only Java reads `///` lines as a comment; KDoc is `/** */` alone.
    if language == Language::Java
        && let Some(comment) = vlie_parser::doc_comment::attached_comment(node)
    {
        return Some(comment);
    }
    doc_token(node).map(AttachedComment::Block)
}

/// The doc comment `node` takes, as CommonMark.
pub(crate) fn node_documentation(node: &SyntaxNode, language: Language) -> Option<String> {
    documentation(node, language, None)
}

/// [`node_documentation`], with the references `links` resolves as links.
fn documentation(
    node: &SyntaxNode,
    language: Language,
    links: Option<&DocLinks<'_>>,
) -> Option<String> {
    Some(match documenting_comment(node, language)? {
        AttachedComment::Block(token) => doc_markdown(token.text(), links),
        AttachedComment::Markdown(lines) => markdown_doc_to_markdown(&lines, links),
    })
}

/// The documentation of the source declaration `ast_id` of `file`, as
/// CommonMark, which hover, completion resolve and signature help share.
/// It reads the file's diet tree, whose leading trivia keeps the comment,
/// and not `ItemTree`, so a comment edit never invalidates a declaration
/// query.
#[salsa::tracked(lru = 128, returns(clone))]
pub(crate) fn doc_comment(db: &dyn Db, file: SourceFile, ast_id: FileAstId) -> Option<Arc<str>> {
    let parse = vlie_parser::queries::expanded_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_def::declaration_nodes(&root, file.language(db));
    let markdown = node_documentation(nodes.get(ast_id.0 as usize)?, file.language(db))?;
    Some(Arc::from(markdown))
}

/// Keep at most `cap` declarations' documentation.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    doc_comment::set_lru_capacity(db, cap);
}

pub(crate) fn doc_token(node: &SyntaxNode) -> Option<SyntaxToken> {
    // The leading trivia sits in whichever child starts the declaration: a
    // modifier list, or a type when there are no modifiers.
    let inside = node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .take_while(|t| t.kind().is_trivia())
        .filter(|t| t.kind() == SyntaxKind::DOC_COMMENT)
        .last();
    let before = || {
        let mut token: Option<SyntaxToken> = node.first_token()?.prev_token();
        while let Some(t) = token {
            match t.kind() {
                SyntaxKind::DOC_COMMENT => return Some(t),
                kind if kind.is_trivia() => token = t.prev_token(),
                _ => return None,
            }
        }
        None
    };
    inside.or_else(before)
}

/// A Javadoc or KDoc comment as CommonMark: inline tags as code, `<p>` as a
/// paragraph break, `<pre>` as a fenced block, and the block tags as
/// labelled sections.
pub fn doc_to_markdown(raw: &str) -> String {
    doc_markdown(raw, None)
}

/// The documentation references of one doc comment that a hover links.
struct DocLinks<'a> {
    db: &'a dyn Db,
    file: SourceFile,
    doc: SyntaxToken,
    kotlin: bool,
    uri: LinkUri<'a>,
}

impl<'a> DocLinks<'a> {
    /// The links of the comment that documents `node` in `file`, when a
    /// client target is given and the comment is workspace source.
    fn new(
        db: &'a dyn Db,
        file: SourceFile,
        node: &SyntaxNode,
        uri: Option<LinkUri<'a>>,
    ) -> Option<Self> {
        let language = file.language(db);
        Some(Self {
            db,
            file,
            doc: documenting_comment(node, language)?.first_token()?.clone(),
            kotlin: language != Language::Java,
            uri: uri?,
        })
    }

    /// `label` as a link to the declaration `reference` names.
    fn link(&self, reference: &str, label: &str) -> Option<String> {
        let found = crate::structure::resolve_reference(self.db, self.file, &self.doc, reference)?;
        let target = (self.uri)(&found)?;
        Some(format!("[{label}]({target})"))
    }

    /// `text` with each KDoc `[name]` that resolves as a link.
    fn kdoc(&self, text: &str) -> String {
        let mut out = String::new();
        let mut rest = text;
        let mut code = false;
        while let Some(at) = rest.find(['[', '`']) {
            out.push_str(&rest[..at]);
            let after = &rest[at..];
            if let Some(tail) = after.strip_prefix('`') {
                code = !code;
                out.push('`');
                rest = tail;
                continue;
            }
            let linked = (!code)
                .then(|| {
                    let (name, tail) = after[1..].split_once(']')?;
                    let plain = !tail.starts_with(['[', '(']);
                    let path = name.split_once(' ').map_or(name, |(path, _)| path);
                    let valid = !path.is_empty()
                        && path
                            .chars()
                            .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '`'));
                    let label = name.rsplit(' ').next().unwrap_or(name);
                    let link =
                        (plain && valid).then(|| self.link(path, &format!("`{label}`")))??;
                    Some((link, name.len() + 2))
                })
                .flatten();
            match linked {
                Some((link, len)) => {
                    out.push_str(&link);
                    rest = &after[len..];
                }
                None => {
                    out.push('[');
                    rest = &after[1..];
                }
            }
        }
        out.push_str(rest);
        out
    }
}

/// [`doc_to_markdown`], with the references `links` resolves as links.
fn doc_markdown(raw: &str, links: Option<&DocLinks<'_>>) -> String {
    let body = raw.trim_start_matches("/**").trim_end_matches("*/");
    let lines: Vec<&str> = body
        .lines()
        .map(|line| {
            let line = line.trim_start();
            line.strip_prefix("* ")
                .or_else(|| line.strip_prefix('*'))
                .unwrap_or(line)
        })
        .collect();
    render_doc(&lines, true, links)
}

/// A JEP 467 Markdown comment, its `///` lines, as CommonMark: the text is
/// already Markdown, so only its inline and block tags are rewritten and
/// its HTML stays as written.
fn markdown_doc_to_markdown(lines: &[SyntaxToken], links: Option<&DocLinks<'_>>) -> String {
    let stripped: Vec<&str> = lines
        .iter()
        .map(|line| {
            let text = line.text();
            text.strip_prefix("///").unwrap_or(text).trim_end()
        })
        .collect();
    let indent = stripped
        .iter()
        .filter(|line| !line.trim().is_empty())
        .map(|line| line.len() - line.trim_start().len())
        .min()
        .unwrap_or(0);
    let lines: Vec<&str> = stripped
        .iter()
        .map(|line| line.get(indent..).unwrap_or(""))
        .collect();
    render_doc(&lines, false, links)
}

/// Which lines of a Markdown comment are code: those of a fenced block, and
/// an indented block after a blank line (CommonMark).
#[derive(Default)]
struct CodeTracker {
    fence: Option<(char, usize)>,
    blank: bool,
    indented: bool,
}

impl CodeTracker {
    fn is_code(&mut self, line: &str) -> bool {
        let trimmed = line.trim();
        let marker = trimmed
            .chars()
            .next()
            .filter(|c| matches!(c, '`' | '~'))
            .map(|c| (c, trimmed.chars().take_while(|&d| d == c).count()))
            .filter(|&(_, run)| run >= 3);
        let code = match (self.fence, marker) {
            (Some((open, length)), Some((c, run))) => {
                if c == open && run >= length && trimmed.chars().all(|d| d == c) {
                    self.fence = None;
                }
                true
            }
            (Some(_), None) => true,
            (None, Some(fence)) => {
                self.fence = Some(fence);
                true
            }
            (None, None) => {
                let indented = !trimmed.is_empty()
                    && (line.starts_with("    ") || line.starts_with('\t'))
                    && (self.blank || self.indented);
                self.indented = indented;
                indented
            }
        };
        self.blank = trimmed.is_empty();
        code
    }
}

/// A Markdown comment's description, with the inline tags outside its code
/// blocks and code spans rewritten.
fn markdown_description(text: &[(String, bool)], links: Option<&DocLinks<'_>>) -> String {
    let mut out = String::new();
    let mut prose = String::new();
    let flush = |prose: &mut String, out: &mut String| {
        if !prose.is_empty() {
            out.push_str(&inline_outside_spans(prose, links));
            prose.clear();
        }
    };
    for (line, is_code) in text {
        if *is_code {
            flush(&mut prose, &mut out);
            out.push_str(line);
            out.push('\n');
        } else {
            prose.push_str(line);
            prose.push('\n');
        }
    }
    flush(&mut prose, &mut out);
    out.trim().to_owned()
}

/// `text` with its inline tags rewritten, except inside a code span.
fn inline_outside_spans(text: &str, links: Option<&DocLinks<'_>>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('`') {
        let length = rest[start..].chars().take_while(|&c| c == '`').count();
        let ticks = &rest[start..start + length];
        let after = &rest[start + length..];
        let Some(end) = after.find(ticks) else {
            break;
        };
        out.push_str(&inline(&rest[..start], links));
        out.push_str(ticks);
        out.push_str(&after[..end + length]);
        rest = &after[end + length..];
    }
    out.push_str(&inline(rest, links));
    out
}

/// The Markdown of a comment's `lines`, their decoration already removed:
/// the description, then the block tags as labelled sections. `html` says
/// whether the description holds Javadoc's HTML, as a `/** */` comment's
/// does, to convert.
fn render_doc(lines: &[&str], html: bool, links: Option<&DocLinks<'_>>) -> String {
    let mut text = Vec::new();
    let mut params = Vec::new();
    let mut returns = None;
    let mut throws = Vec::new();
    let mut see = Vec::new();
    let mut receiver = None;
    let mut properties = Vec::new();
    let mut constructors = Vec::new();
    let mut samples = Vec::new();
    let mut suppress = Vec::new();
    let mut current: Option<(String, String)> = None;
    let mut flush = |current: &mut Option<(String, String)>,
                     params: &mut Vec<String>,
                     returns: &mut Option<String>,
                     throws: &mut Vec<String>,
                     see: &mut Vec<String>,
                     receiver: &mut Option<String>| {
        let Some((tag, value)) = current.take() else {
            return;
        };
        let raw = value.trim();
        let see_link = (tag == "see")
            .then(|| {
                let reference = raw.split_whitespace().next()?;
                let plain = !raw.starts_with(['<', '"', '`', '[', '{']);
                let label = format!("`{}`", reference.replace('#', "."));
                let link = links?.link(reference, &label).filter(|_| plain)?;
                Some(format!("{link}{}", inline(&raw[reference.len()..], links)))
            })
            .flatten();
        let value = see_link.unwrap_or_else(|| inline(raw, links));
        let (first, rest) = value.split_once(' ').unwrap_or((value.as_str(), ""));
        let first = first.trim_matches(['[', ']']);
        match tag.as_str() {
            "param" => params.push(format!("- `{first}` {}", rest.trim())),
            "return" | "returns" => *returns = Some(value.clone()),
            "throws" | "exception" => throws.push(format!("- `{first}` {}", rest.trim())),
            "see" => see.push(format!("- {value}")),
            "receiver" => *receiver = Some(value.clone()),
            "property" => properties.push(format!("- `{first}` {}", rest.trim())),
            "constructor" => constructors.push(value),
            "sample" => samples.push(format!("- {value}")),
            "suppress" => suppress.push(value),
            _ => {}
        }
    };
    // A Markdown comment's code, fenced or indented, is text: no tag starts
    // in it and no inline tag is rewritten in it.
    let mut code = CodeTracker::default();
    for &line in lines {
        let trimmed = line.trim();
        let in_code = !html && current.is_none() && code.is_code(line);
        if in_code {
            text.push((line.to_owned(), true));
        } else if let Some(rest) = trimmed.strip_prefix('@') {
            flush(
                &mut current,
                &mut params,
                &mut returns,
                &mut throws,
                &mut see,
                &mut receiver,
            );
            let (tag, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            current = Some((tag.to_owned(), value.to_owned()));
        } else if let Some((_, value)) = &mut current {
            value.push(' ');
            value.push_str(trimmed);
        } else {
            text.push((line.to_owned(), false));
        }
    }
    flush(
        &mut current,
        &mut params,
        &mut returns,
        &mut throws,
        &mut see,
        &mut receiver,
    );
    let mut out = if html {
        let joined: Vec<&str> = text.iter().map(|(line, _)| line.as_str()).collect();
        html_to_markdown(&inline(joined.join("\n").trim(), links))
    } else {
        markdown_description(&text, links)
    };
    let mut section = |title: &str, body: String| {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!("**{title}**"));
        if body.starts_with('-') {
            out.push('\n');
        } else {
            out.push(' ');
        }
        out.push_str(&body);
    };
    if let Some(receiver) = receiver {
        section("Receiver", receiver);
    }
    if !params.is_empty() {
        section("Parameters", params.join("\n"));
    }
    if let Some(returns) = returns {
        section("Returns", returns);
    }
    if !throws.is_empty() {
        section("Throws", throws.join("\n"));
    }
    if !see.is_empty() {
        section("See also", see.join("\n"));
    }
    for (title, values) in [
        ("Properties", properties),
        ("Constructor", constructors),
        ("Samples", samples),
        ("Suppress", suppress),
    ] {
        if !values.is_empty() {
            section(title, values.join("\n"));
        }
    }
    out
}

/// `{@code x}`, `{@literal x}`, `{@link X}` and `{@linkplain X label}` as
/// code spans, the last by its label.
fn inline(text: &str, links: Option<&DocLinks<'_>>) -> String {
    let plain = |text: &str| match links {
        Some(links) if links.kotlin => links.kdoc(text),
        _ => text.to_owned(),
    };
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("{@") {
        out.push_str(&plain(&rest[..start]));
        let after = &rest[start + 2..];
        // `{@code}` may hold braces of its own, so the tag ends at the brace
        // that balances its opening one.
        let Some(end) = closing_brace(after) else {
            out.push_str(&plain(&rest[start..]));
            return out;
        };
        let inner = &after[..end];
        let (tag, value) = inner.split_once(char::is_whitespace).unwrap_or((inner, ""));
        let value = value.trim();
        let (reference, shown) = match tag {
            "linkplain" | "link" => {
                let (reference, label) = split_reference(value);
                let shown = if label.is_empty() { reference } else { label };
                (Some(reference), shown.replace('#', "."))
            }
            _ => (None, value.to_owned()),
        };
        let code = format!("`{}`", shown.trim_start_matches('.'));
        let linked = reference.and_then(|reference| links?.link(reference, &code));
        out.push_str(&linked.unwrap_or(code));
        rest = &after[end + 1..];
    }
    out.push_str(&plain(rest));
    out
}

/// The offset of the `}` that closes an inline tag whose text starts at
/// `text`, counting the braces the tag's own text opens.
fn closing_brace(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (at, c) in text.char_indices() {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => return Some(at),
            '}' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// A `{@link}` value as its reference and its label: the reference ends at
/// the first space outside its parameter list, as in
/// `Strings#pad(String, int) the padder`.
fn split_reference(value: &str) -> (&str, &str) {
    let mut depth = 0usize;
    for (at, c) in value.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            c if c.is_whitespace() && depth == 0 => {
                return (&value[..at], value[at..].trim());
            }
            _ => {}
        }
    }
    (value, "")
}

/// The few HTML tags Javadoc uses, as CommonMark.
fn html_to_markdown(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let Some(start) = rest.find('<') else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let lower = after.to_ascii_lowercase();
        if lower.starts_with("<pre>") {
            let end = lower.find("</pre>").unwrap_or(after.len());
            let code = after[5..end].trim_matches('\n');
            out.push_str("\n```\n");
            out.push_str(code);
            out.push_str("\n```\n");
            rest = after.get(end + 6..).unwrap_or("");
            continue;
        }
        let Some(close) = after.find('>') else {
            out.push_str(after);
            break;
        };
        let closing = lower.starts_with("</");
        let tag = lower[1..close].trim_start_matches('/');
        match tag.split_whitespace().next().unwrap_or("") {
            "p" | "br" if !closing => out.push_str("\n\n"),
            "code" | "tt" => out.push('`'),
            "b" | "strong" => out.push_str("**"),
            "i" | "em" => out.push('*'),
            "li" if !closing => out.push_str("\n- "),
            _ => {}
        }
        rest = &after[close + 1..];
    }
    // A tag next to a line break leaves more than one blank line.
    while out.contains("\n\n\n") {
        out = out.replace("\n\n\n", "\n\n");
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {

    /// REQ-8706: hover on a library method shows its parameters by the
    /// names its source archive gives, else by type, never `argN`.
    #[test]
    fn a_library_method_hover_shows_source_names_or_else_types() {
        let text = "import p.Box;\nclass U { void f(Box box) { box.put(\"k\", 1); } }";
        for (source, expected) in [
            (None, "put(String, int)"),
            (
                Some(crate::test_jar::BOX_SOURCE),
                "put(String key, int count)",
            ),
        ] {
            let (db, file, _dir) = crate::test_jar::nameless_box(text, source);
            let offset = TextSize::from(text.find("put").unwrap() as u32 + 1);
            let markdown = hover(db.db(), file, offset).unwrap().markdown;
            assert!(markdown.contains(expected), "{markdown}");
            assert!(!markdown.contains("arg0"), "{markdown}");
        }
    }
    use vlie_salsa::TestDb;

    use super::*;
    use crate::render::type_ref_text;
    use vlie_def::TypeRef;

    /// Java platform types have the same declaration in hover and signature help.
    #[test]
    fn kotlin_library_hover_and_signature_help_show_platform_types() {
        let text = "import p.Box\nfun f(box: Box) { box.put(\"a\", 1) }";
        let (db, file, _dir) = crate::test_jar::nameless_box_in(text, None, Language::Kotlin);
        let start = text.find("put(").unwrap() as u32;
        let hovered = hover(db.db(), file, TextSize::from(start + 1)).unwrap();
        let expected = "fun put(String!, Int): Unit";
        assert!(hovered.markdown.contains(expected), "{}", hovered.markdown);
        let help = crate::signature_help(db.db(), file, TextSize::from(start + 4)).unwrap();
        assert_eq!(help.signatures[0].label, expected);
    }

    /// Cross-language source hover keeps Java's platform return type in Kotlin.
    #[test]
    fn java_return_type_uses_the_hovered_language() {
        let mut db = TestDb::new();
        let java = "package p; public class Lib { public String read() { return null; } }";
        let java_file = db.add_java(java).0;
        let kotlin = "import p.Lib\nfun call(lib: Lib) = lib.read()";
        let kotlin_file = db.add_kotlin(kotlin).0;
        db.seal_workspace();
        let java_hover = hover(
            db.db(),
            java_file,
            TextSize::from(java.find("read").unwrap() as u32 + 1),
        )
        .unwrap();
        assert!(
            java_hover.markdown.contains("String read()"),
            "{}",
            java_hover.markdown
        );
        let kotlin_hover = hover(
            db.db(),
            kotlin_file,
            TextSize::from(kotlin.find("read").unwrap() as u32 + 1),
        )
        .unwrap();
        assert!(
            kotlin_hover.markdown.contains("fun read(): String!"),
            "{}",
            kotlin_hover.markdown
        );
    }

    #[test]
    fn kotlin_hover_maps_java_lang_names_without_a_jdk_and_respects_shadowing() {
        let mut db = TestDb::new();
        db.add_java(
            "package p; public class Lib { public Integer when() { return null; } public Object get() { return null; } }",
        );
        db.add_java("package q; public class Object {}");
        db.add_java("package q; public class Other { public Object read() { return null; } }");
        let text = "import p.Lib\nimport q.Other\nfun call(lib: Lib, other: Other) { lib.`when`(); lib.get(); other.read() }";
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for (name, expected) in [
            ("when", "fun `when`(): Int!"),
            ("get", "fun get(): Any!"),
            ("read", "fun read(): Object!"),
        ] {
            let offset = TextSize::from(text.find(name).unwrap() as u32 + 1);
            let result =
                hover(db.db(), file, offset).unwrap_or_else(|| panic!("no hover for {name}"));
            assert!(
                result.markdown.contains(expected),
                "{name}: {}",
                result.markdown
            );
        }
    }

    #[test]
    fn java_hover_reads_the_resolved_jvm_facade_member() {
        let mut db = TestDb::new();
        db.add_file_at("api/Api.kt", "package api\nclass A\nobject Single\nval top: Int = 1\nfun first(n: Int): Int = n\nfun second(s: String, xs: IntArray): String = s\nfun inferred() = 1\nfun A.ext(vararg xs: Int, last: String): A = this", Language::Kotlin);
        let text = "import api.ApiKt; import api.A; import api.Single; class U { void f(A a) { ApiKt.first(1); ApiKt.second(\"x\", new int[0]); ApiKt.inferred(); ApiKt.getTop(); ApiKt.ext(a, new int[0], \"x\"); } }";
        let file = db.add_java(text).0;
        db.seal_workspace();
        for (name, expected) in [
            ("Single", "class Single"),
            ("first", "int first(int n)"),
            ("second", "String second(String s, int[] xs)"),
            ("inferred", "int inferred()"),
            ("getTop", "int getTop()"),
            ("ext", "A ext(A $this$ext, int[] xs, String last)"),
        ] {
            let offset = TextSize::from(text.find(name).unwrap() as u32 + 1);
            let result = hover(db.db(), file, offset).unwrap();
            assert!(
                result.markdown.contains(expected),
                "{name}: {}",
                result.markdown
            );
        }
    }

    #[test]
    fn kotlin_hover_and_signature_help_preserve_java_void_and_platform_substitution() {
        let mut db = TestDb::new();
        db.add_java("package api; public class Base<E> { public E get(E e) { return e; } public void add(E e) {} }");
        let text = "import api.Base\nclass S\nfun call(b: Base<S>, s: S) { b.get(s); b.add(s) }";
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let class = hover(
            db.db(),
            file,
            TextSize::from(text.find("Base").unwrap() as u32 + 1),
        )
        .unwrap();
        assert!(
            class.markdown.contains("class Base<E>"),
            "{}",
            class.markdown
        );
        for (name, declaration, instantiated) in [
            ("get", "fun get(e: E!): E!", "fun get(e: S!): S!"),
            ("add", "fun add(e: E!): Unit", "fun add(e: S!): Unit"),
        ] {
            let start = text.find(name).unwrap();
            let result = hover(db.db(), file, TextSize::from(start as u32 + 1)).unwrap();
            assert!(result.markdown.contains(declaration), "{}", result.markdown);
            let help = crate::signature_help(
                db.db(),
                file,
                TextSize::from((start + name.len() + 1) as u32),
            )
            .unwrap();
            assert_eq!(help.signatures[help.active_signature].label, instantiated);
        }
    }

    #[test]
    fn kotlin_hover_signature_marks_nullable_arrays() {
        use vlie_types::Nullability;

        for (nullable, expected) in [
            (Nullability::Nullable, "Array<String!>?"),
            (Nullability::Unknown, "Array<String!>!"),
        ] {
            let ty = TypeRef::Array {
                element: Box::new(TypeRef::named([], vlie_def::Name::new("String"))),
                nullable,
            };
            assert_eq!(type_ref_text(&ty, true), expected);
        }
    }

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
    }

    /// REQ-2542: a member called on a lambda's implicit `it` names its
    /// declaration, whatever gives the lambda its parameter.
    #[test]
    fn a_member_of_the_implicit_it_hovers_as_its_declaration() {
        let text = "class Box { fun size(): Int = 1 }\n\
                    fun interface Sizer { fun of(box: Box): Int }\n\
                    fun sized(s: Sizer) {}\n\
                    val typed: (Box) -> Int = { it.size() }\n\
                    val extended: Box.(Box) -> Int = { it.size() }\n\
                    fun f() { sized { it.size() } }\n\
                    val made = Sizer { it.size() }\n\
                    fun outer(): (Box) -> Int = { object { fun n() = it.size() }; 1 }\n\
                    fun inner(): (Box) -> Int = { val task = { it.size() }; task() }\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for nth in 0..6 {
            let offset = at(text, "it.size", nth) + TextSize::from(4);
            let found = hover(db.db(), file, offset).unwrap_or_else(|| panic!("hover {nth}"));
            assert!(
                found.markdown.contains("fun size(): Int") && found.markdown.contains("Box"),
                "{nth}: {}",
                found.markdown
            );
        }
    }

    /// REQ-2542: `it` in `Box.(Int) -> Unit` is the `Int` parameter, not the
    /// receiver.
    #[test]
    fn the_implicit_it_of_a_receiver_function_type_is_its_parameter() {
        let text = "class Box { fun size(): Int = 1 }\n\
                    class Count { fun up(by: Int): Int = by }\n\
                    val extended: Box.(Count) -> Unit = { it.up(size()) }\n\
                    val counted: Box.(Int) -> Unit = { val n = it; n }\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for (needle, expected) in [
            ("up(size", "fun up(by: Int): Int"),
            ("size())", "fun size(): Int"),
            ("n = it", "val n: Int"),
        ] {
            let found = hover(db.db(), file, at(text, needle, 0)).unwrap();
            assert!(
                found.markdown.contains(expected),
                "{needle}: {}",
                found.markdown
            );
        }
    }

    #[test]
    fn java_hover_uses_the_bodies_after_an_annotated_recovery_boundary() {
        let text = "class A { void a() { int x;\n\
                    @Override public int hashCode() { return 1; }\n\
                    public int foo(int pfoo) { return pfoo; }\n\
                    public long bar(long pbar) { return pbar; }\n\
                    public int baz(int pbaz) { return pbaz; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for (name, expected) in [
            ("pfoo", "int pfoo"),
            ("pbar", "long pbar"),
            ("pbaz", "int pbaz"),
        ] {
            let found = hover(db.db(), file, at(text, name, 1)).unwrap();
            assert!(
                found.markdown.contains(expected),
                "{name}: {}",
                found.markdown
            );
        }
    }

    #[test]
    fn early_hover_uses_only_written_declarations() {
        use vlie_salsa::AvailabilityLevel::*;
        for (language, text) in [
            (
                Language::Java,
                "/** Docs */ class Box { void f() { int count = 0; var inferred = count; } }",
            ),
            (
                Language::Kotlin,
                "/** Docs */ class Box { fun f() { val count: Int = 0; val inferred = count } }",
            ),
        ] {
            let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
            let mut db = TestDb::with_logs_at(logs.clone(), Lexical);
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let show = |db: &TestDb, name| hover(db.db(), file, at(text, name, 0));
            assert!(show(&db, "Box").is_none());
            db.set_availability(OpenFilesParsed);
            *logs.lock() = Some(Vec::new());
            let header = show(&db, "Box").unwrap();
            assert!(header.markdown.contains("class Box") && header.markdown.contains("Docs"));
            assert!(show(&db, "count").is_none());
            assert!(
                !logs
                    .lock()
                    .as_ref()
                    .unwrap()
                    .join("")
                    .contains("workspace_type_index")
            );
            db.set_availability(FullyParsed);
            let written = show(&db, "count").unwrap();
            assert!(
                written.markdown.to_lowercase().contains("int"),
                "{written:?}"
            );
            assert!(show(&db, "inferred").is_none());
            let queries = logs.lock().take().unwrap().join("");
            assert!(!queries.contains("inference("), "{queries}");
        }
    }

    #[test]
    fn hover_links_the_parsed_reference_a_javadoc_writes() {
        let text = "class A<T> {\n  void put(T item) {}\n  /** {@link A<T>#put} and {@link item}. */\n  void run(int item) {}\n  void use() { run(1); }\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let uri = |destination: &crate::navigation::Destination| match destination {
            crate::navigation::Destination::Workspace(target) => {
                Some(format!("vlie:{}", &text[target.focus_range]))
            }
            crate::navigation::Destination::Library(_) => None,
        };
        let linked = hover_linked(db.db(), file, at(text, "run(1)", 0), Some(&uri))
            .unwrap()
            .markdown;
        assert!(linked.contains("](vlie:put)"), "{linked}");
        assert!(!linked.contains("](vlie:item)"), "{linked}");
    }

    /// REQ-9843: a hover links the references of a doc comment that
    /// resolve, Javadoc `{@link}`, `{@linkplain}` and `@see` and KDoc
    /// `[name]`, and shows the rest as code.
    #[test]
    fn hover_links_resolved_documentation_references() {
        for (language, text, name) in [
            (
                Language::Java,
                "class B { void g() {} }\nclass A {\n  /** Runs {@link B#g()}, {@linkplain B the type} and {@link Nope}.\n   * @see B */\n  void run() {}\n  void use() { run(); }\n}",
                "run();",
            ),
            (
                Language::Kotlin,
                "class B { fun g() {} }\nclass A {\n  /** Runs [B.g], [B] and [Nope]. */\n  fun run() {}\n  fun use() { run() }\n}",
                "run() }",
            ),
            (
                Language::Java,
                "class B { void g() {} }\nclass A {\n  /// Runs {@link B#g()}, {@linkplain B the type} and {@link Nope}.\n  /// @see B\n  void run() {}\n  void use() { run(); }\n}",
                "run();",
            ),
        ] {
            let mut db = TestDb::new();
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let uri = |destination: &crate::navigation::Destination| match destination {
                crate::navigation::Destination::Workspace(target) => {
                    Some(format!("vlie:{}", &text[target.focus_range]))
                }
                crate::navigation::Destination::Library(_) => None,
            };
            let offset = at(text, name, 0);
            let linked = hover_linked(db.db(), file, offset, Some(&uri))
                .unwrap()
                .markdown;
            assert!(linked.contains("(vlie:g)"), "{linked}");
            assert!(linked.contains("(vlie:B)"), "{linked}");
            assert!(
                !linked.contains("(vlie:Nope)") && linked.contains("Nope"),
                "{linked}"
            );
            let plain = hover(db.db(), file, offset).unwrap().markdown;
            assert!(
                !plain.contains("](vlie:") && !plain.contains("]("),
                "{plain}"
            );
            if language == Language::Java {
                assert!(linked.contains("- [`B`](vlie:B)"), "{linked}");
            }
        }
    }

    /// REQ-1342: before inference a Java variable shows the type it was
    /// declared with, the dimensions its own declarator or parameter adds
    /// and a variable arity included, which declarators sharing one type
    /// don't share.
    #[test]
    fn early_hover_shows_each_declarator_its_own_dimensions() {
        let text = "class Box { void f(int grid[][], String... rest) { int a[], b = 0; } }";
        let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs_at(logs.clone(), vlie_salsa::AvailabilityLevel::FullyParsed);
        let file = db.add_java(text).0;
        db.seal_workspace();
        *logs.lock() = Some(Vec::new());
        for (name, shown) in [
            ("a[]", "int[] a"),
            ("b =", "int b"),
            ("grid", "int[][] grid"),
            ("rest", "String... rest"),
        ] {
            let found = hover(db.db(), file, at(text, name, 0)).unwrap();
            assert!(found.markdown.contains(shown), "{name}: {}", found.markdown);
        }
        let queries = logs.lock().take().unwrap().join("");
        assert!(!queries.contains("inference("), "{queries}");
    }

    /// REQ-1334, ADR-0766: a name in an annotation's element value has the
    /// hover of its declaration.
    #[test]
    fn names_in_element_values_have_a_hover() {
        let text = crate::navigation::tests::ELEMENT_VALUES;
        let mut db = TestDb::new();
        let file = db
            .add_file_at("q/U.java", text, vlie_salsa::Language::Java)
            .0;
        db.seal_workspace();
        for (needle, shows) in [
            ("C.class", "class C"),
            ("Inner.K", "class Inner"),
            ("K)", "int K"),
            ("W)", "W"),
            ("V; }", "V"),
        ] {
            let shown = hover(db.db(), file, at(text, needle, 0))
                .unwrap_or_else(|| panic!("{needle} has no hover"));
            assert!(
                shown.markdown.contains(shows),
                "{needle}: {}",
                shown.markdown
            );
            assert_eq!(shown.range.start(), at(text, needle, 0));
        }
    }

    #[test]
    fn a_method_shows_its_header_container_and_doc() {
        let text = "package p;\nclass A {\n  /**\n   * Adds {@code n} twice.\n   * <p>Fast.\n   \
                    * @param n the count\n   * @return the sum\n   */\n  @Deprecated\n  \
                    public static int twice(int n, String... rest) { return n + n; }\n  \
                    int f() { return twice(2); }\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(text, "twice(2", 0)).unwrap();
        assert_eq!(
            shown.markdown,
            "```java\npublic static int twice(int n, String... rest)\n```\n\n*p.A*\n\n---\n\n\
             Adds `n` twice.\n\nFast.\n\n**Parameters**\n- `n` the count\n\n**Returns** the sum"
        );
        assert_eq!(shown.range.start(), at(text, "twice(2", 0));
    }

    #[test]
    fn a_local_shows_its_inferred_type_in_the_file_language() {
        let text = "class Box {}\nclass A { void f() { var b = new Box(); b.hashCode(); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(text, "b =", 0)).unwrap();
        assert_eq!(shown.markdown, "```java\nBox b\n```");

        let kotlin = "class Box\nfun f() { val b = Box(); b.hashCode() }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(kotlin).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(kotlin, "b.hash", 0)).unwrap();
        assert_eq!(shown.markdown, "```kotlin\nval b: Box\n```");
    }

    /// RES-1078 F4: capture conversion gives each use of a `G<?>` local its
    /// own captured type, and hover shows the declared one (REQ-1342).
    #[test]
    fn a_local_shows_its_declared_type_not_a_uses_captured_type() {
        let text = "class G<T> { T get() { return null; } }\n\
                    class A { void f(G<?> g) { G<?> h = g; h.get(); g.get(); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(text, "h.get", 0)).unwrap();
        assert_eq!(shown.markdown, "```java\nG<?> h\n```");
        let shown = hover(db.db(), file, at(text, "g.get", 0)).unwrap();
        assert_eq!(shown.markdown, "```java\nG<?> g\n```");
    }

    /// BUG-0926: a Kotlin function's hover shows its signature without its
    /// expression body, and an enum entry's without the comma after it
    /// (REQ-8767).
    #[test]
    fn a_kotlin_function_stops_at_its_expression_body_and_an_entry_at_its_comma() {
        let text = "package k\nenum class Color(val rgb: Int) {\n  RED(1), GREEN(2);\n  \
                    fun hex(): String = \"#\" + rgb\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let shown = |needle: &str| {
            let markdown = hover(db.db(), file, at(text, needle, 0)).unwrap().markdown;
            markdown.lines().nth(1).unwrap_or_default().to_owned()
        };
        assert_eq!(shown("hex"), "fun hex(): String");
        assert_eq!(shown("RED"), "RED(1)");
    }

    /// A named argument's `=` belongs to the argument, not to a body.
    #[test]
    fn a_named_argument_stays_in_the_header() {
        let text = "package k\nopen class Base(val x: Int)\nclass C : Base(x = 1) {}\n\
                    enum class Color(val rgb: Int) {\n  RED(rgb = 1);\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let shown = |needle: &str| {
            let markdown = hover(db.db(), file, at(text, needle, 0)).unwrap().markdown;
            markdown.lines().nth(1).unwrap_or_default().to_owned()
        };
        assert_eq!(shown("RED"), "RED(rgb = 1)");
        assert_eq!(shown("C :"), "class C : Base(x = 1)");
    }

    #[test]
    fn a_kotlin_property_stops_at_its_initializer() {
        let text = "package k\nclass C {\n  /** The size. */\n  val size: Int = 3\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(text, "size", 1)).unwrap();
        assert_eq!(
            shown.markdown,
            "```kotlin\nval size: Int\n```\n\n*k.C*\n\n---\n\nThe size."
        );
    }

    #[test]
    fn a_doc_comment_on_its_own_line_before_a_plain_method_is_found() {
        let text = "class A {\n  /** Counts. */\n  int count() { return 0; }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(text, "count", 0)).unwrap();
        assert!(shown.markdown.ends_with("Counts."), "{}", shown.markdown);
    }

    #[test]
    fn a_markdown_doc_comment_is_shown_as_commonmark() {
        let text = "class A {\n  /// Counts the `items`.\n  ///\n  /// - one\n  ///   - two\n  /// @param n how many\n  /// @return the count\n  int count(int n) { return n; }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(text, "count(int", 0)).unwrap();
        assert!(
            shown.markdown.ends_with(
                "Counts the `items`.\n\n- one\n  - two\n\n**Parameters**\n- `n` how many\n\n**Returns** the count"
            ),
            "{}",
            shown.markdown
        );
    }

    #[test]
    fn a_markdown_doc_comment_keeps_its_code_as_written() {
        let text = "class A {\n  /// Run it:\n  ///\n  /// ```java\n  /// @Override\n  /// void f() { {@code x} }\n  /// ```\n  ///\n  /// Then `{@code y}` and {@code z}.\n  /// @param n how many\n  int count(int n) { return n; }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(text, "count(int", 0)).unwrap();
        assert!(
            shown.markdown.contains(
                "Run it:\n\n```java\n@Override\nvoid f() { {@code x} }\n```\n\nThen `{@code y}` and `z`."
            ),
            "{}",
            shown.markdown
        );
        assert!(
            shown.markdown.ends_with("**Parameters**\n- `n` how many"),
            "{}",
            shown.markdown
        );
    }

    #[test]
    fn a_markdown_doc_comment_drops_exactly_three_slashes() {
        let text = "class A {\n  ////// x\n  int count() { return 0; }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(text, "count()", 0)).unwrap();
        assert!(shown.markdown.ends_with("\n/// x"), "{}", shown.markdown);
    }

    #[test]
    fn kotlin_reads_kdoc_only() {
        let text = "/// not documentation\nfun plain() {}\n/** KDoc. */\n/// a note\nfun documented() {}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let plain = hover(db.db(), file, at(text, "plain", 0)).unwrap();
        assert!(!plain.markdown.contains("---"), "{}", plain.markdown);
        let documented = hover(db.db(), file, at(text, "documented", 0)).unwrap();
        assert!(
            documented.markdown.ends_with("KDoc."),
            "{}",
            documented.markdown
        );
    }

    #[test]
    fn a_comment_edit_runs_the_doc_comment_query_again_once() {
        let text = "class A {\n  /** Counts. */\n  int count() { return 0; }\n  int other() { return 0; }\n}\n";
        let logs = Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        let file = db.add_java(text).0;
        db.seal_workspace();
        let runs = |logs: &parking_lot::Mutex<Option<Vec<String>>>| {
            logs.lock()
                .take()
                .unwrap_or_default()
                .iter()
                .filter(|event| event.contains("doc_comment("))
                .count()
        };
        {
            let symbol = crate::symbol_at(db.db(), file, at(text, "count()", 0)).unwrap();
            *logs.lock() = Some(Vec::new());
            let first = source_documentation(db.db(), &symbol).unwrap();
            assert_eq!(&*first, "Counts.");
            assert_eq!(runs(&logs), 1);
            // Hover, completion resolve and signature help read the memo.
            *logs.lock() = Some(Vec::new());
            let again = source_documentation(db.db(), &symbol).unwrap();
            let view = crate::navigation::symbol_view(db.db(), file);
            let resolved = symbol_documentation(db.db(), view, &symbol, Language::Java).unwrap();
            assert!(resolved.ends_with("Counts."));
            assert!(Arc::ptr_eq(&first, &again));
            assert_eq!(runs(&logs), 0);
        }
        // An edit to the comment runs the query once and shows the new text.
        let edited_text = text.replace("Counts.", "Counts the items.");
        db.set_file_text(file, &edited_text);
        let symbol = crate::symbol_at(db.db(), file, at(&edited_text, "count()", 0)).unwrap();
        *logs.lock() = Some(Vec::new());
        let edited = source_documentation(db.db(), &symbol).unwrap();
        assert_eq!(&*edited, "Counts the items.");
        assert_eq!(runs(&logs), 1);
    }

    #[test]
    fn doc_markup_becomes_commonmark() {
        let doc = "/**\n * See {@link java.util.List#add list add} and <b>this</b>.\n * <pre>\n * x();\n * </pre>\n * @throws IOException when the disk fails\n * @see Other\n */";
        assert_eq!(
            doc_to_markdown(doc),
            "See `list add` and **this**.\n\n```\nx();\n```\n\n**Throws**\n- `IOException` when the disk fails\n\n**See also**\n- Other"
        );
    }

    /// BUG-0926: a library constructor's signature has no return type,
    /// though its class file says `void` (REQ-8767). Skipped on a machine
    /// without a JDK.
    #[test]
    fn a_library_constructor_shows_no_return_type() {
        let Some(image) = vlie_stubs::detect_jdk().path().map(|p| p.to_path_buf()) else {
            return;
        };
        let text = "class A { Object f() { return new StringBuilder(\"x\"); } }";
        let (mut db, file) = TestDb::single_java(text);
        let entry = vlie_salsa::JarEntry::new(image, [9u8; 16]);
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![entry]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        let Some(symbol) = crate::symbol_at(db.db(), file, at(text, "StringBuilder", 0)) else {
            return;
        };
        let view = crate::navigation::symbol_view(db.db(), file);
        let signature = library_signature(db.db(), view, &symbol, false).unwrap();
        assert!(signature.starts_with("StringBuilder("), "{signature}");
    }

    /// BUG-0926: a link whose parameter list holds a space shows its whole
    /// reference, and a code span keeps the braces it holds (REQ-8767).
    #[test]
    fn inline_tags_keep_parameter_lists_and_nested_braces() {
        assert_eq!(
            inline("See {@link Strings#pad(String, int)}.", None),
            "See `Strings.pad(String, int)`."
        );
        assert_eq!(
            inline("{@link Strings#pad(String, int) the padder}", None),
            "`the padder`"
        );
        assert_eq!(
            inline("{@code Map<K, V> m = {}}", None),
            "`Map<K, V> m = {}`"
        );
    }

    #[test]
    fn package_and_type_parameter_references_have_headers() {
        let text = "package demo.api; class A<T extends A> { T item; }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let shown = hover(db.db(), file, at(text, "api", 0)).unwrap();
        assert!(
            shown.markdown.contains("package demo.api"),
            "{}",
            shown.markdown
        );
        for index in 0..2 {
            let shown = hover(db.db(), file, at(text, "T", index)).unwrap();
            assert!(shown.markdown.contains("T extends A"), "{}", shown.markdown);
        }
    }

    #[test]
    fn smart_cast_hover_is_local_to_the_guarded_use() {
        let text = "open class Base\nclass Sub : Base()\nfun f(x: Base) { if (x is Sub) { x.hashCode() }; x.hashCode() }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for (index, ty) in [(0, "Sub"), (1, "Base")] {
            let shown = hover(db.db(), file, at(text, "x.hash", index)).unwrap();
            assert!(
                shown.markdown.contains(&format!("x: {ty}")),
                "{}",
                shown.markdown
            );
        }
    }
}
