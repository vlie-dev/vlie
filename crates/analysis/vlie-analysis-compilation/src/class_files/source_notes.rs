// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the class file of a source class holds of its annotations, for a
//! Java compilation that reads it as a class file: another
//! compilation's Java class, or any Kotlin class, which kotlinc compiles
//! before javac reads its output.
//!
//! The driver here reads the item tree, which both languages share; how an
//! annotation, its elements and a nested annotation are written is each
//! language's own, in [`java`] and [`kotlin`].

mod java;
mod kotlin;

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_item_tree::decl_syntax::{annotation_nodes, default_value_node, parameter_nodes};
use vlie_item_tree::{ClassItem, ClassKind, Item, MemberItem, TypeRef};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

/// How one language writes annotations.
trait AnnotationSyntax {
    /// The written name of the annotation `node`'s interface.
    fn annotation_name(&self, node: &SyntaxNode) -> Vec<SmolStr>;
    /// The element values the annotation `node` gives, each with its name
    /// when it writes one.
    fn elements(&self, node: &SyntaxNode) -> Vec<SyntaxNode>;
    /// Whether `node` may be a nested annotation inside a value: Java's
    /// `@Inner(...)`, Kotlin's `Inner(...)`, which only its callee's
    /// resolution tells from a call.
    fn may_be_nested(&self, node: &SyntaxNode) -> bool;
}

/// Set the LRU memo capacity for [`source_class_notes`].
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    source_class_notes::set_lru_capacity(db, cap);
}

/// What the class file of each class `file` declares holds of its
/// annotations, by the class's path: the enum constants the declaration
/// annotations of the class and its members and parameters and its
/// elements' defaults name, each with the annotation interface whose element
/// it is the value of, and the annotation interfaces given a value
/// (ADR-0695). An annotation whose interface has `SOURCE` retention is in no
/// class file, and one a body holds is in none javac reads. A constant is
/// read written qualified by its enum class, `Mode.DELEGATING`, and as a
/// bare name a single-static or static-on-demand import brings in.
#[salsa::tracked(returns(clone), lru = 128)]
pub fn source_class_notes(
    db: &dyn Db,
    file: SourceFile,
) -> Arc<[(Box<[SmolStr]>, vlie_binary_declarations::ReadNotes)]> {
    let syntax: &dyn AnnotationSyntax = match file.language(db) {
        Language::Java => &java::Java,
        Language::Kotlin => &kotlin::Kotlin,
        _ => return Arc::from([]),
    };
    let language = file.language(db);
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let root = vlie_parse_queries::queries::full_cst(db, file).cst();
    let declarations = vlie_item_tree::declaration_nodes(&root, language);
    let file_id = file.file_id(db);
    let mut out = Vec::new();
    let mut classes: Vec<(vlie_declaration_types::ItemLoc, &ClassItem)> = tree
        .items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Class(class) => Some((
                vlie_declaration_types::ItemLoc::top_level(i as u32),
                &**class,
            )),
            _ => None,
        })
        .collect();
    while let Some((loc, class)) = classes.pop() {
        let fqn = vlie_declaration_index::compute_fqn(file_id, tree, &loc);
        let class_path = fqn.class_path.clone();
        let owner = TypeId::new(db, DeclOrigin::Source(file_id), fqn);
        let reader = Reader {
            db,
            from: file_id,
            owner,
            syntax,
        };
        let mut notes = vlie_binary_declarations::ReadNotes::default();
        for (index, member) in class.members.iter().enumerate() {
            if let MemberItem::Nested(inner) = member {
                classes.push((loc.clone().nested(index as u32), inner));
            }
        }
        for written in written_by_class(class, &declarations, language) {
            match written {
                Written::Annotations(annotations) => {
                    reader.declaration_annotations(&annotations, &mut notes);
                }
                Written::Default(default) => reader.value(&default, None, &mut notes),
            }
        }
        out.push((class_path, notes));
    }
    Arc::from(out)
}

/// What a compiler writes into a class file as one attribute, or as the two
/// that hold the annotations of either retention.
enum Written {
    /// The annotations of a declaration, or those of all the parameters of
    /// one.
    Annotations(Vec<SyntaxNode>),
    /// The default value an annotation interface's element gives.
    Default(SyntaxNode),
}

/// What `class` and its members other than nested classes write, read from
/// the nodes `declarations` holds by [`vlie_item_tree::FileAstId`], in the
/// order a class file holds it: the class, then its fields, then its
/// constructors and methods, each in source order. Which constant of a
/// missing enum class javac looks up first decides what it reports.
fn written_by_class(
    class: &ClassItem,
    declarations: &[SyntaxNode],
    language: Language,
) -> Vec<Written> {
    let annotations = |nodes: &[SyntaxNode]| {
        let nodes = nodes
            .iter()
            .flat_map(|node| annotation_nodes(node, language));
        Written::Annotations(nodes.collect())
    };
    let mut written = Vec::new();
    if let Some(node) = declarations.get(class.ast_id.0 as usize) {
        written.push(annotations(std::slice::from_ref(node)));
        if class.kind == ClassKind::Record {
            written.push(annotations(&parameter_nodes(node, language)));
        }
    }
    let mut methods = Vec::new();
    let mut last_field = None;
    for member in class.members.iter() {
        let (ast_id, is_method) = match member {
            MemberItem::Field(f) => (f.ast_id, false),
            MemberItem::Property(p) => (p.ast_id, false),
            MemberItem::EnumConstant(e) => (e.ast_id, false),
            MemberItem::Method(m) => (m.ast_id, true),
            MemberItem::Constructor(c) => (c.ast_id, true),
            MemberItem::Nested(_) | MemberItem::Initializer(_) | MemberItem::TypeAlias(_) => {
                continue;
            }
        };
        // A synthesized member has no syntax of its own, and the class's.
        let node = declarations
            .get(ast_id.0 as usize)
            .filter(|_| ast_id != class.ast_id);
        let Some(node) = node else {
            continue;
        };
        // The primary constructor visits annotations on its property parameters.
        if node.kind() == SyntaxKind::KT_CLASS_PARAM {
            continue;
        }
        let own = annotations(std::slice::from_ref(node));
        if !is_method {
            // Each variable in `int a, b;` has its own ID, but the replay
            // walk maps consecutive IDs to the same annotated declaration.
            if last_field.replace(node) != Some(node) {
                written.push(own);
            }
            continue;
        }
        // A Java annotation interface's element writes its default after
        // `default`, where an array is each of its values beside the other.
        if language == Language::Java {
            methods.extend(
                node.children_with_tokens()
                    .skip_while(|e| e.kind() != SyntaxKind::DEFAULT_KW)
                    .filter_map(|e| e.into_node())
                    .map(Written::Default),
            );
        }
        methods.push(own);
        let parameters = parameter_nodes(node, language);
        methods.push(annotations(&parameters));
        // A Kotlin annotation class's elements are its primary constructor's
        // parameters, defaults included.
        if class.kind == ClassKind::AnnotationDecl && language == Language::Kotlin {
            let defaults = parameters
                .iter()
                .filter_map(|parameter| default_value_node(parameter, language));
            methods.extend(defaults.map(Written::Default));
        }
    }
    written.append(&mut methods);
    written
}

/// Which class files hold the annotations of an interface.
#[derive(Copy, Clone, PartialEq, Eq)]
enum Retention {
    /// None.
    Source,
    /// Those of every annotated class, in the attribute for annotations a
    /// running program doesn't see, which comes second.
    Class,
    /// Those of every annotated class, in the attribute that comes first.
    Runtime,
}

/// Reads the annotations of the source class `owner` as its class file
/// holds them.
struct Reader<'a, 'db> {
    db: &'db dyn Db,
    /// The file declaring `owner`, whose compilation wrote its class file.
    from: vlie_salsa::FileId,
    owner: TypeId<'db>,
    syntax: &'a dyn AnnotationSyntax,
}

impl<'db> Reader<'_, 'db> {
    /// The type the written name `segments` names in `owner`.
    fn resolve(&self, segments: &[SmolStr]) -> Option<TypeId<'db>> {
        resolve_class_name(self.db, self.owner, segments)
    }

    fn kind(&self, tid: TypeId<'db>) -> vlie_declaration_types::DeclKind {
        vlie_declaration_index::type_decl_from(self.db, self.from, tid).kind(self.db)
    }

    /// Notes the declaration annotations `nodes` whose interface keeps them
    /// in the class file, in the order it holds them: a compiler writes the
    /// ones with `RUNTIME` retention first.
    fn declaration_annotations(
        &self,
        nodes: &[SyntaxNode],
        notes: &mut vlie_binary_declarations::ReadNotes,
    ) {
        let mut invisible = Vec::new();
        for node in nodes {
            // One that gives no element a value notes nothing, so its
            // interface isn't resolved.
            let elements = self.syntax.elements(node);
            if elements.is_empty() {
                continue;
            }
            let Some(interface) = self.resolve(&self.syntax.annotation_name(node)) else {
                continue;
            };
            match self.retention(interface) {
                Retention::Source => {}
                Retention::Class => invisible.push((elements, interface)),
                Retention::Runtime => self.annotation_elements(&elements, interface, notes),
            }
        }
        for (elements, interface) in invisible {
            self.annotation_elements(&elements, interface, notes);
        }
    }

    /// The retention `@Retention` gives the annotation interface
    /// `interface`, in Java or Kotlin, or its language's default.
    fn retention(&self, interface: TypeId<'db>) -> Retention {
        let (named, default) = match interface.origin(self.db) {
            DeclOrigin::Source(file) => {
                let named = vlie_declaration_index::type_decl_from(self.db, file, interface)
                    .annotations(self.db)
                    .iter()
                    .find_map(|annotation| {
                        let reference = TypeRef::named(
                            annotation.qualifier.clone().unwrap_or_default(),
                            annotation.name.clone(),
                        );
                        let retention = vlie_name_resolution::resolve_supertype_ref(
                            self.db, interface, &reference,
                        )?;
                        let expected_enum = match super::binary_name(self.db, retention).as_str() {
                            "java.lang.annotation.Retention" => {
                                "java.lang.annotation.RetentionPolicy"
                            }
                            "kotlin.annotation.Retention" => {
                                "kotlin.annotation.AnnotationRetention"
                            }
                            _ => return None,
                        };
                        let argument = annotation.arguments.iter().find(|argument| {
                            argument
                                .name
                                .as_ref()
                                .is_none_or(|name| name.as_str() == "value")
                        })?;
                        let segments = argument
                            .enum_constant
                            .as_deref()?
                            .iter()
                            .map(|name| SmolStr::new(name.as_str()))
                            .collect::<Vec<_>>();
                        let (enum_class, member) = enum_constant_in_scope(
                            self.db,
                            file,
                            vlie_declaration_index::enclosing_class_type_id(self.db, interface),
                            &segments,
                            |reference| {
                                vlie_name_resolution::resolve_supertype_ref(
                                    self.db, interface, reference,
                                )
                            },
                        )?;
                        (super::binary_name(self.db, enum_class) == expected_enum).then_some(member)
                    });
                let kotlin = self
                    .db
                    .lookup_file(file)
                    .is_some_and(|source| source.language(self.db) == Language::Kotlin);
                let default = if kotlin {
                    Retention::Runtime
                } else {
                    Retention::Class
                };
                (named, default)
            }
            _ => {
                let named = vlie_declaration_index::type_decl_from(self.db, self.from, interface)
                    .read_notes(self.db)
                    .and_then(|notes| notes.retention);
                (named, Retention::Class)
            }
        };
        match named.as_deref() {
            Some("SOURCE") => Retention::Source,
            Some("RUNTIME") => Retention::Runtime,
            // Kotlin's name of `CLASS`.
            Some("CLASS" | "BINARY") => Retention::Class,
            _ => default,
        }
    }

    /// Notes the elements of a declaration annotation of `interface`.
    fn annotation_elements(
        &self,
        elements: &[SyntaxNode],
        interface: TypeId<'db>,
        notes: &mut vlie_binary_declarations::ReadNotes,
    ) {
        let binary = self.annotation_type(interface, notes);
        for element in elements {
            self.value(element, Some(&binary), notes);
        }
    }

    /// Notes that an annotation of `interface` gives an element a value, and
    /// gives the interface's binary name.
    fn annotation_type(
        &self,
        interface: TypeId<'db>,
        notes: &mut vlie_binary_declarations::ReadNotes,
    ) -> SmolStr {
        let binary = SmolStr::new(super::binary_name(self.db, interface));
        if !notes.annotation_types.contains(&binary) {
            notes.annotation_types.push(binary.clone());
        }
        binary
    }

    /// Notes the enum constants and nested annotations the value `node`
    /// gives an element of the interface `annotation`, `None` for the
    /// class's own element default, in the order they are written.
    fn value(
        &self,
        node: &SyntaxNode,
        annotation: Option<&SmolStr>,
        notes: &mut vlie_binary_declarations::ReadNotes,
    ) {
        // The value being read, and below it the ones it is nested in, each
        // with the interface whose element it is the value of.
        let mut walks = vec![(node.preorder(), annotation.cloned())];
        while let Some((walk, current_annotation)) = walks.last_mut() {
            let current = match walk.next() {
                Some(rowan::WalkEvent::Enter(current)) => current,
                Some(rowan::WalkEvent::Leave(_)) => continue,
                None => {
                    walks.pop();
                    continue;
                }
            };
            if is_element_name(&current) {
                walk.skip_subtree();
                continue;
            }
            if self.syntax.may_be_nested(&current)
                && let Some(interface) = self.resolve(&self.syntax.annotation_name(&current))
                && self.kind(interface) == vlie_declaration_types::DeclKind::AnnotationDecl
            {
                walk.skip_subtree();
                let elements = self.syntax.elements(&current);
                if !elements.is_empty() {
                    let binary = self.annotation_type(interface, notes);
                    let elements = elements.iter().rev();
                    walks.extend(elements.map(|e| (e.preorder(), Some(binary.clone()))));
                }
                continue;
            }
            let Some(segments) = name_segments(&current) else {
                continue;
            };
            walk.skip_subtree();
            if let Some((enum_class, constant)) = self.enum_constant(&segments) {
                notes.annotation_enum_constants.push(
                    vlie_binary_declarations::AnnotationEnumConstant {
                        annotation: current_annotation.clone(),
                        enum_class: SmolStr::new(super::binary_name(self.db, enum_class)),
                        constant,
                    },
                );
            }
        }
    }

    /// The enum class and constant the name `segments` denotes: `Mode.X`
    /// qualified by its class, or a bare `X` an import of the enum's
    /// constant or of all its members brings in.
    fn enum_constant(&self, segments: &[SmolStr]) -> Option<(TypeId<'db>, SmolStr)> {
        enum_constant_in_scope(
            self.db,
            self.from,
            Some(self.owner),
            segments,
            |reference| {
                vlie_name_resolution::resolve_type_ref_in_class(self.db, self.owner, reference)
            },
        )
    }
}

/// A written type name in its declaration scope, including imports and
/// enclosing classes.
fn resolve_class_name<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    segments: &[SmolStr],
) -> Option<TypeId<'db>> {
    vlie_name_resolution::resolve_type_ref_in_class(db, owner, &written_type_ref(segments)?)
}

fn written_type_ref(segments: &[SmolStr]) -> Option<TypeRef> {
    let (name, qualifier) = segments.split_last()?;
    Some(TypeRef::named(
        qualifier
            .iter()
            .map(|name| vlie_item_tree::Name::new(name.as_str()))
            .collect::<Vec<_>>(),
        vlie_item_tree::Name::new(name.as_str()),
    ))
}

/// The actual enum member denoted by an annotation value. A bare name
/// uses the declaration resolver's language import precedence, including
/// aliasing; a qualified name resolves its enum class and its member.
fn enum_constant_in_scope<'db>(
    db: &'db dyn Db,
    from: vlie_salsa::FileId,
    innermost: Option<TypeId<'db>>,
    segments: &[SmolStr],
    resolve_type: impl FnOnce(&TypeRef) -> Option<TypeId<'db>>,
) -> Option<(TypeId<'db>, SmolStr)> {
    use vlie_declaration_types::MemberDeclKind;
    use vlie_name_resolution::{Namespace, ResolvedName};

    let (name, qualifier) = segments.split_last()?;
    let (class, member) = if qualifier.is_empty() {
        let file = db.lookup_file(from)?;
        let imports = vlie_name_resolution::import_map::file_import_map(db, file);
        let enclosing: Vec<_> = std::iter::successors(innermost, |class| {
            vlie_declaration_index::enclosing_class_type_id(db, *class)
        })
        .collect();
        let resolved = vlie_name_resolution::resolve_name_in_class(
            db,
            &imports,
            from,
            &enclosing,
            name,
            Namespace::Value,
        );
        let [
            ResolvedName::Member {
                owner,
                member_index,
            },
        ] = resolved.as_slice()
        else {
            return None;
        };
        let member =
            vlie_declaration_index::type_decl_from(db, from, *owner).member(db, *member_index)?;
        (*owner, member)
    } else {
        let class = resolve_type(&written_type_ref(qualifier)?)?;
        let member = vlie_declaration_index::type_decl_from(db, from, class)
            .members(db)
            .iter()
            .find(|member| {
                member.name.as_str() == name.as_str()
                    && matches!(member.kind, MemberDeclKind::EnumConstant)
            })?
            .clone();
        (class, member)
    };
    if matches!(member.kind, MemberDeclKind::EnumConstant) {
        Some((class, SmolStr::new(member.name.as_str())))
    } else {
        None
    }
}

/// Whether `node` is the name an element value writes before its `=`,
/// `mode` in `mode = Mode.X`, which names no constant.
fn is_element_name(node: &SyntaxNode) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    parent
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::EQ)
        .is_some_and(|eq| node.text_range().end() <= eq.text_range().start())
}

/// The names of `node` when its tokens are identifiers and dots alone, a
/// name such as `Mode.DELEGATING` or a bare `DELEGATING`.
fn name_segments(node: &SyntaxNode) -> Option<Vec<SmolStr>> {
    let mut segments = Vec::new();
    let mut dots = 0;
    for token in node
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
    {
        match token.kind() {
            SyntaxKind::IDENT => {
                segments.push(SmolStr::new(vlie_parse_queries::identifier_name(
                    token.text(),
                )));
            }
            SyntaxKind::DOT => dots += 1,
            kind if kind.is_trivia() => {}
            _ => return None,
        }
    }
    (!segments.is_empty() && segments.len() == dots + 1).then_some(segments)
}
