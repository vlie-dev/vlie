// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the class file of a source class holds of its annotations, for a
//! Java compilation that reads it as a class file (ADR-0695): another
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
use vlie_common::{Language, SyntaxKind};
use vlie_def::decl_syntax::{annotation_nodes, default_value_node, parameter_nodes};
use vlie_def::{ClassItem, ImportItem, Item, MemberItem, TypeRef};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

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
) -> Arc<[(Box<[SmolStr]>, vlie_stubs::ReadNotes)]> {
    let syntax: &dyn AnnotationSyntax = match file.language(db) {
        Language::Java => &java::Java,
        Language::Kotlin => &kotlin::Kotlin,
        _ => return Arc::from([]),
    };
    let language = file.language(db);
    let tree = vlie_def::queries::item_tree(db, file);
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let declarations = vlie_def::declaration_nodes(&root, language);
    let file_id = file.file_id(db);
    let mut out = Vec::new();
    let mut classes: Vec<(vlie_def::ItemLoc, &ClassItem)> = tree
        .items
        .iter()
        .enumerate()
        .filter_map(|(i, item)| match item {
            Item::Class(class) => Some((vlie_def::ItemLoc::top_level(i as u32), &**class)),
            _ => None,
        })
        .collect();
    while let Some((loc, class)) = classes.pop() {
        let fqn = vlie_def::compute_fqn(file_id, tree, &loc);
        let class_path = fqn.class_path.clone();
        let owner = TypeId::new(db, DeclOrigin::Source(file_id), fqn);
        let reader = Reader {
            db,
            from: file_id,
            owner,
            imports: &tree.imports,
            syntax,
        };
        let mut notes = vlie_stubs::ReadNotes::default();
        for (index, member) in class.members.iter().enumerate() {
            if let MemberItem::Nested(inner) = member {
                classes.push((loc.clone().nested(index as u32), inner));
            }
        }
        let written = Written::of_class(class, &declarations, language);
        for annotation in &written.annotations {
            reader.declaration_annotation(annotation, &mut notes);
        }
        for default in &written.defaults {
            reader.value(default, None, &mut notes);
        }
        out.push((class_path, notes));
    }
    Arc::from(out)
}

/// The annotation nodes a class and its members write as declaration
/// annotations, and the default values its elements give.
#[derive(Default)]
struct Written {
    annotations: Vec<SyntaxNode>,
    defaults: Vec<SyntaxNode>,
}

impl Written {
    /// What `class` and its members other than nested classes write, read
    /// from the nodes `declarations` holds by [`vlie_def::FileAstId`].
    fn of_class(class: &ClassItem, declarations: &[SyntaxNode], language: Language) -> Self {
        let mut written = Self::default();
        if let Some(class_node) = declarations.get(class.ast_id.0 as usize) {
            written.annotations_of(class_node, language);
            if class.kind == vlie_def::ClassKind::Record {
                for component in parameter_nodes(class_node, language) {
                    written.annotations_of(&component, language);
                }
            }
        }
        let mut last_field = None;
        for member in class.members.iter() {
            let ast_id = match member {
                MemberItem::Field(f) => f.ast_id,
                MemberItem::Property(p) => p.ast_id,
                MemberItem::Method(m) => m.ast_id,
                MemberItem::Constructor(c) => c.ast_id,
                MemberItem::EnumConstant(e) => e.ast_id,
                MemberItem::Nested(_) | MemberItem::Initializer(_) | MemberItem::TypeAlias(_) => {
                    continue;
                }
            };
            if ast_id == class.ast_id {
                // Synthesized members have no syntax of their own.
                continue;
            }
            let Some(node) = declarations.get(ast_id.0 as usize) else {
                continue;
            };
            // The primary constructor visits annotations on its property parameters.
            if node.kind() == SyntaxKind::KT_CLASS_PARAM {
                continue;
            }
            // Each variable in `int a, b;` has its own ID, but the replay
            // walk maps consecutive IDs to the same annotated declaration.
            if node.kind() == SyntaxKind::FIELD_DECL && last_field.replace(node) == Some(node) {
                continue;
            }
            written.annotations_of(node, language);
            match member {
                MemberItem::Method(_) => {
                    for parameter in parameter_nodes(node, language) {
                        written.annotations_of(&parameter, language);
                    }
                    // A Java annotation interface's element writes its
                    // default after `default`.
                    if language == Language::Java {
                        written.defaults.extend(default_value_node(node, language));
                    }
                }
                MemberItem::Constructor(_) => {
                    for parameter in parameter_nodes(node, language) {
                        written.annotations_of(&parameter, language);
                        // A Kotlin annotation class's elements are its
                        // primary constructor's parameters, defaults
                        // included.
                        if class.kind == vlie_def::ClassKind::AnnotationDecl {
                            written
                                .defaults
                                .extend(default_value_node(&parameter, language));
                        }
                    }
                }
                _ => {}
            }
        }
        written
    }

    /// Adds the annotations the declaration `node` writes.
    fn annotations_of(&mut self, node: &SyntaxNode, language: Language) {
        self.annotations.extend(annotation_nodes(node, language));
    }
}

/// Reads the annotations of the source class `owner` as its class file
/// holds them.
struct Reader<'a, 'db> {
    db: &'db dyn Db,
    /// The file declaring `owner`, whose compilation wrote its class file.
    from: vlie_salsa::FileId,
    owner: TypeId<'db>,
    imports: &'a [ImportItem],
    syntax: &'a dyn AnnotationSyntax,
}

impl<'db> Reader<'_, 'db> {
    /// The type the written name `segments` names in `owner`.
    fn resolve(&self, segments: &[SmolStr]) -> Option<TypeId<'db>> {
        let (name, qualifier) = segments.split_last()?;
        let type_ref = TypeRef::named(
            qualifier
                .iter()
                .map(|s| vlie_def::Name::new(s.as_str()))
                .collect::<Vec<_>>(),
            vlie_def::Name::new(name.as_str()),
        );
        vlie_resolve::resolve_type_ref_in_class(self.db, self.owner, &type_ref)
    }

    fn kind(&self, tid: TypeId<'db>) -> vlie_def::DeclKind {
        vlie_def::type_decl_from(self.db, self.from, tid).kind(self.db)
    }

    /// Notes the declaration annotation `node` when its interface keeps it
    /// in the class file.
    fn declaration_annotation(&self, node: &SyntaxNode, notes: &mut vlie_stubs::ReadNotes) {
        // One that gives no element a value notes nothing, so its interface
        // isn't resolved.
        let elements = self.syntax.elements(node);
        if elements.is_empty() {
            return;
        }
        let Some(interface) = self.resolve(&self.syntax.annotation_name(node)) else {
            return;
        };
        if self.source_retention(interface) {
            return;
        }
        self.annotation_elements(elements, interface, notes);
    }

    /// Whether the annotation interface `interface` has `SOURCE`
    /// retention, which keeps its annotations out of every class file.
    fn source_retention(&self, interface: TypeId<'db>) -> bool {
        match interface.origin(self.db) {
            DeclOrigin::Source(file) => vlie_def::type_decl_from(self.db, file, interface)
                .annotations(self.db)
                .iter()
                .any(|a| {
                    a.simple_name_is("Retention")
                        && a.arguments.iter().any(|arg| {
                            arg.enum_constant
                                .as_ref()
                                .is_some_and(|c| c.as_str() == "SOURCE")
                        })
                }),
            DeclOrigin::Bytecode => vlie_def::type_decl_from(self.db, self.from, interface)
                .read_notes(self.db)
                .and_then(|n| n.retention)
                .is_some_and(|r| r == "SOURCE"),
            _ => false,
        }
    }

    /// Notes the elements of an annotation of `interface`: the interface,
    /// when it gives an element a value, and its values.
    fn annotation_elements(
        &self,
        elements: Vec<SyntaxNode>,
        interface: TypeId<'db>,
        notes: &mut vlie_stubs::ReadNotes,
    ) {
        if elements.is_empty() {
            return;
        }
        let binary = SmolStr::new(super::binary_name(self.db, interface));
        if !notes.annotation_types.contains(&binary) {
            notes.annotation_types.push(binary.clone());
        }
        for element in elements {
            self.value(&element, Some(&binary), notes);
        }
    }

    /// Notes the enum constants and nested annotations the value `node`
    /// gives an element of the interface `annotation`, `None` for the
    /// class's own element default.
    fn value(
        &self,
        node: &SyntaxNode,
        annotation: Option<&SmolStr>,
        notes: &mut vlie_stubs::ReadNotes,
    ) {
        let mut worklist: Vec<(SyntaxNode, Option<SmolStr>)> =
            vec![(node.clone(), annotation.cloned())];
        while let Some((value_node, current_annotation)) = worklist.pop() {
            let mut walk = value_node.preorder();
            while let Some(event) = walk.next() {
                let rowan::WalkEvent::Enter(current) = event else {
                    continue;
                };
                if is_element_name(&current) {
                    walk.skip_subtree();
                    continue;
                }
                if self.syntax.may_be_nested(&current)
                    && let Some(interface) = self.resolve(&self.syntax.annotation_name(&current))
                    && self.kind(interface) == vlie_def::DeclKind::AnnotationDecl
                {
                    let elements = self.syntax.elements(&current);
                    if !elements.is_empty() {
                        let binary = SmolStr::new(super::binary_name(self.db, interface));
                        if !notes.annotation_types.contains(&binary) {
                            notes.annotation_types.push(binary.clone());
                        }
                        for element in elements.into_iter().rev() {
                            worklist.push((element, Some(binary.clone())));
                        }
                    }
                    walk.skip_subtree();
                    continue;
                }
                let Some(segments) = name_segments(&current) else {
                    continue;
                };
                walk.skip_subtree();
                if let Some((enum_class, constant)) = self.enum_constant(&segments) {
                    notes
                        .annotation_enum_constants
                        .push(vlie_stubs::AnnotationEnumConstant {
                            annotation: current_annotation.clone(),
                            enum_class: SmolStr::new(super::binary_name(self.db, enum_class)),
                            constant,
                        });
                }
            }
        }
    }

    /// The enum class and constant the name `segments` denotes: `Mode.X`
    /// qualified by its class, or a bare `X` an import of the enum's
    /// constant or of all its members brings in.
    fn enum_constant(&self, segments: &[SmolStr]) -> Option<(TypeId<'db>, SmolStr)> {
        let (constant, class) = segments.split_last()?;
        let enum_class = if class.is_empty() {
            self.imported_enum(constant)?
        } else {
            self.resolve(class)?
        };
        (self.kind(enum_class) == vlie_def::DeclKind::Enum).then(|| (enum_class, constant.clone()))
    }

    /// The enum class whose constant `name` an import brings in by name,
    /// `import static p.E.X` or Kotlin's `import p.E.X`, or on demand,
    /// `import static p.E.*`, when that class declares it.
    fn imported_enum(&self, name: &str) -> Option<TypeId<'db>> {
        let segments = |path: &[vlie_def::Name]| -> Vec<SmolStr> {
            path.iter().map(|n| SmolStr::new(n.as_str())).collect()
        };
        self.imports.iter().find_map(|import| match import {
            ImportItem::StaticNamed { path, member, .. } if member.as_str() == name => {
                self.resolve(&segments(path))
            }
            ImportItem::Named { path, .. } if path.last().is_some_and(|n| n.as_str() == name) => {
                self.resolve(&segments(&path[..path.len() - 1]))
            }
            ImportItem::Star { path, .. } | ImportItem::StaticStar { path, .. } => {
                self.resolve(&segments(path)).filter(|tid| {
                    vlie_def::type_decl_from(self.db, self.from, *tid)
                        .members(self.db)
                        .iter()
                        .any(|m| m.name.as_str() == name)
                })
            }
            _ => None,
        })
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
                segments.push(SmolStr::new(vlie_parser::identifier_name(token.text())));
            }
            SyntaxKind::DOT => dots += 1,
            kind if kind.is_trivia() => {}
            _ => return None,
        }
    }
    (!segments.is_empty() && segments.len() == dots + 1).then_some(segments)
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// The constants the notes of class `path` of `file` hold, each with
    /// the annotation interface it is a value of, sorted.
    fn constants(db: &TestDb, file: SourceFile, path: &str) -> Vec<(Option<SmolStr>, SmolStr)> {
        let notes = source_class_notes(db.db(), file);
        let (_, notes) = notes
            .iter()
            .find(|(p, _)| p.iter().map(SmolStr::as_str).eq([path]))
            .unwrap_or_else(|| panic!("no notes for {path}"));
        let mut constants: Vec<_> = notes
            .annotation_enum_constants
            .iter()
            .map(|c| (c.annotation.clone(), c.constant.clone()))
            .collect();
        constants.sort();
        constants
    }

    fn of(annotation: Option<&str>, constant: &str) -> (Option<SmolStr>, SmolStr) {
        (annotation.map(SmolStr::new), SmolStr::new(constant))
    }

    /// Each declaration annotation is read from its declaration's node, its
    /// parameters' and its components', and an element's default from the
    /// value after `default`, whatever offset the declaration sits at.
    #[test]
    fn java_declarations_note_their_annotations_and_defaults() {
        let mut db = TestDb::new();
        db.add_java("package p; public enum E { X, Y, Z }");
        db.add_java(
            "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Ann { E e(); }",
        );
        let (file, _) = db.add_java(
            "package p;\n\
             public class C {\n\
             \x20 void body() { int a = 1; a++; }\n\
             \x20 @Ann(e = E.X) int first, second;\n\
             \x20 @Ann(e = E.Y) void m(@Ann(e = E.Z) int q) {}\n\
             }\n",
        );
        let (record, _) = db.add_java("package p; public record R(@Ann(e = E.Y) int x) {}");
        let (explicit, _) = db.add_java(
            "package p; public record S(@Ann(e = E.Y) int x) { public S(int x) { this.x = x; } }",
        );
        let (element, _) = db.add_java("package p; public @interface D { E e() default E.Z; }");
        db.seal_workspace();
        let ann = Some("p.Ann");
        assert_eq!(
            constants(&db, file, "C"),
            [of(ann, "X"), of(ann, "Y"), of(ann, "Z")]
        );
        assert_eq!(constants(&db, record, "R"), [of(ann, "Y")]);
        assert_eq!(constants(&db, explicit, "S"), [of(ann, "Y")]);
        assert_eq!(constants(&db, element, "D"), [of(None, "Z")]);
    }

    /// A Kotlin primary constructor's `val` parameter declares a property
    /// too, and its annotation is written once, on the parameter, so the
    /// class file holds it once.
    #[test]
    fn a_kotlin_constructor_property_notes_its_annotation_once() {
        let mut db = TestDb::new();
        db.add_java("package p; public enum E { X, Y, Z }");
        db.add_java(
            "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Ann { E e(); }",
        );
        let (file, _) = db.add_kotlin(
            "package p\n\
             class K(@Ann(e = E.Y) val p: Int) {\n\
             \x20 @Ann(e = E.Z) fun m(@Ann(e = E.X) q: Int) {}\n\
             }\n\
             annotation class D(val e: E = E.Z)\n",
        );
        db.seal_workspace();
        let ann = Some("p.Ann");
        assert_eq!(
            constants(&db, file, "K"),
            [of(ann, "X"), of(ann, "Y"), of(ann, "Z")]
        );
        assert_eq!(constants(&db, file, "D"), [of(None, "Z")]);
    }

    #[test]
    fn nested_annotation_worklist_records_inner_enum_constants() {
        let mut db = TestDb::new();
        db.add_java("package p; public enum E { X, Y }");
        db.add_java(
            "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Inner { E e(); }",
        );
        db.add_java(
            "package p; import java.lang.annotation.*; \
             @Retention(RetentionPolicy.RUNTIME) public @interface Outer { Inner value(); }",
        );
        let (file, _) = db.add_java(
            "package p; @Outer(@Inner(e = E.Y)) public class C {}",
        );
        db.seal_workspace();
        assert_eq!(constants(&db, file, "C"), [of(Some("p.Inner"), "Y")]);
    }
}
