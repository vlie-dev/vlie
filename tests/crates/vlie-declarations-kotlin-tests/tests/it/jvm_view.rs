// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared by the JVM projection tests: a Kotlin file projected in one
//! compilation, and its classes written as `javap -p` writes a class file.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

// The projection resolves through the entry this crate submits.
use vlie_name_resolution as _;

use vlie_declaration_types::ItemLoc;
use vlie_declarations_kotlin::jvm_projection::{JvmProjection, jvm_projection};
use vlie_item_tree::item_tree::{
    ClassItem, ClassKind, FunctionItem, ImportItem, Item, MemberItem, Modifiers, Name, ParamItem,
    PrimitiveType, TypeParam, TypeRef, Visibility, WildcardBound,
};
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, FileCompilations, FileId, JarEntry, KotlincOptions,
    Language, SourceFile, TestDb, VlieDatabase,
};

/// The declarations of the standard library the projections name.
pub(crate) const STDLIB: &str = "package kotlin\n\
     @JvmInline value class Result<out T>(val value: Any?)\n\
     @JvmInline value class UByte(val data: Byte)\n\
     @JvmInline value class UShort(val data: Short)\n\
     @JvmInline value class UInt(val data: Int)\n\
     @JvmInline value class ULong(val data: Long)\n\
     @JvmInline value class UIntArray(val storage: IntArray)\n\
     @JvmInline value class ULongArray(val storage: LongArray)\n";

/// A projected file and the database that holds it.
pub(crate) struct View {
    pub(crate) db: TestDb,
    pub(crate) file: SourceFile,
}

impl View {
    /// `src/Sample.kt` holding `source`, compiled as the module `main`.
    pub(crate) fn of(source: &str) -> Self {
        Self::among(&[], source)
    }

    /// [`View::of`] with further Kotlin files in the same compilation.
    pub(crate) fn among(others: &[&str], source: &str) -> Self {
        Self::compiled(others, "src/Sample.kt", source, &["-module-name=main"])
    }

    /// The Kotlin file `path` compiled with the kotlinc options `options`.
    pub(crate) fn compiled(others: &[&str], path: &str, source: &str, options: &[&str]) -> Self {
        Self::project(&[], others, path, source, options)
    }

    /// [`View::of`] with Java files in the same compilation.
    pub(crate) fn beside_java(java: &[&str], source: &str) -> Self {
        Self::project(java, &[], "src/Sample.kt", source, &["-module-name=main"])
    }

    /// [`View::of`] with the classes of `tests/fixtures/jvm-library.jar` and a
    /// slice of the standard library on the classpath.
    pub(crate) fn over_library(source: &str) -> Self {
        let mut view = Self::of(source);
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"));
        let jars = [
            "tests/fixtures/jvm-library.jar",
            "../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar",
        ]
        .into_iter()
        .zip(0..)
        .map(|(jar, hash)| JarEntry::new(fixtures.join(jar), [hash; 16]))
        .collect();
        let classpath = ClasspathInput::new(view.db.db(), jars);
        view.db.db_mut().set_classpath(classpath);
        view
    }

    fn project(java: &[&str], others: &[&str], path: &str, source: &str, options: &[&str]) -> Self {
        let mut db = TestDb::new();
        let mut files: Vec<_> = java.iter().map(|java| db.add_java(java).1).collect();
        for other in others {
            files.push(db.add_kotlin(other).1);
        }
        let (file, id) = db.add_file_at(path, source, Language::Kotlin);
        files.push(id);
        db.seal_workspace();
        compile(&mut db, &files, options);
        Self { db, file }
    }

    pub(crate) fn projection(&self) -> &JvmProjection {
        jvm_projection(self.db.db(), self.file)
    }

    /// The projected class at `path`, its names separated by dots.
    pub(crate) fn class(&self, path: &str) -> &ClassItem {
        self.located(path).1
    }

    /// Where the projected class at `path` sits.
    pub(crate) fn loc(&self, path: &str) -> ItemLoc {
        self.located(path).0
    }

    fn located(&self, path: &str) -> (ItemLoc, &ClassItem) {
        let tree = &self.projection().tree;
        let mut names = path.split('.');
        let first = names.next().unwrap();
        let (mut loc, mut class) = tree
            .items
            .iter()
            .enumerate()
            .find_map(|(index, item)| match item {
                Item::Class(c) if class_name(c) == first => {
                    Some((ItemLoc::top_level(index as u32), c.as_ref()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no class {first}"));
        for name in names {
            let (index, nested) = class
                .members
                .iter()
                .enumerate()
                .find_map(|(index, member)| match member {
                    MemberItem::Nested(c) if class_name(c) == name => Some((index, c.as_ref())),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("no class {name} in {path}"));
            loc = loc.nested(index as u32);
            class = nested;
        }
        (loc, class)
    }

    /// Checks the members Java can name in the class at `path` against the
    /// lines `javap` prints for it, in any order. A class with no constructor
    /// is read as having the implicit one (JLS 8.8.9).
    #[track_caller]
    pub(crate) fn assert_members(&self, path: &str, javap: &[&str]) {
        let class = self.class(path);
        let name = class_name(class);
        let mut actual: Vec<String> = self
            .members(path)
            .into_iter()
            .filter(|line| line != "-" && !line.starts_with("class "))
            .collect();
        let implicit = match class.kind {
            ClassKind::Class | ClassKind::Record => Some("public"),
            ClassKind::Enum => Some("private"),
            _ => None,
        };
        if let Some(visibility) = implicit
            && !class
                .members
                .iter()
                .any(|m| matches!(m, MemberItem::Constructor(_)))
            && !self.is_facade(class)
        {
            actual.push(format!("{visibility} {name}()"));
        }
        actual.sort();
        let mut expected: Vec<&str> = javap.to_vec();
        expected.sort();
        assert_eq!(actual, expected, "the members of {path}");
    }

    /// Whether `class` is the facade of the file's top-level members, which
    /// is no class Kotlin declares.
    fn is_facade(&self, class: &ClassItem) -> bool {
        let last = self.projection().tree.items.last();
        matches!(last, Some(Item::Class(c)) if std::ptr::eq(c.as_ref(), class))
            && class.superclass.is_none()
    }

    /// Checks the headers of classes against the ones `javap` prints, with
    /// the supertypes in one list and `java.lang.Object` left out.
    #[track_caller]
    pub(crate) fn assert_headers(&self, javap: &[(&str, &str)]) {
        let actual: Vec<(&str, String)> = javap
            .iter()
            .map(|(path, _)| (*path, self.header(path)))
            .collect();
        let expected: Vec<(&str, String)> = javap
            .iter()
            .map(|(path, header)| (*path, (*header).to_owned()))
            .collect();
        assert_eq!(actual, expected);
    }

    /// The header of the class at `path`.
    pub(crate) fn header(&self, path: &str) -> String {
        header(self.class(path), &self.names(path))
    }

    /// The members of the class at `path`, slot by slot, `-` for a slot no
    /// name finds.
    pub(crate) fn members(&self, path: &str) -> Vec<String> {
        let class = self.class(path);
        let names = self.names(path);
        class
            .members
            .iter()
            .map(|member| render_member(class, member, &names))
            .collect()
    }

    /// The methods, constructors and fields of the class at `path` named
    /// `name`, in order.
    pub(crate) fn named(&self, path: &str, name: &str) -> Vec<String> {
        let class = self.class(path);
        let names = self.names(path);
        class
            .members
            .iter()
            .filter(|member| match member {
                MemberItem::Method(f) => f.name.as_str() == name,
                MemberItem::Field(f) => f.name.as_str() == name,
                MemberItem::Constructor(_) => name == "<init>",
                _ => false,
            })
            .map(|member| render_member(class, member, &names))
            .collect()
    }

    /// What the names in the members of the class at `path` mean.
    fn names(&self, path: &str) -> Names<'_> {
        let tree = &self.projection().tree;
        let package = tree
            .package
            .as_ref()
            .map(|p| p.segments().iter().map(|s| format!("{s}.")).collect())
            .unwrap_or_default();
        let ends = path.match_indices('.').map(|(at, _)| at);
        let classes = ends
            .chain([path.len()])
            .map(|end| (path[..end].to_owned(), self.class(&path[..end])))
            .collect();
        Names {
            db: self.db.db(),
            package,
            imports: &tree.imports,
            classes,
        }
    }
}

/// What a projected type's names mean: the projection leaves them as its file
/// writes them, where `javap` writes every name in full.
struct Names<'a> {
    db: &'a VlieDatabase,
    /// The file's package with a trailing dot.
    package: String,
    imports: &'a [ImportItem],
    /// The classes around the type with their paths, outermost first.
    classes: Vec<(String, &'a ClassItem)>,
}

impl Names<'_> {
    /// The path of what the first segment `head` of a type's name names, when
    /// the file's own package doesn't say.
    fn resolve(&self, head: &str) -> Option<String> {
        let nested = self.classes.iter().rev().find(|(_, class)| {
            class
                .members
                .iter()
                .any(|m| matches!(m, MemberItem::Nested(c) if class_name(c) == head))
        });
        if let Some((path, _)) = nested {
            return Some(format!("{path}.{head}"));
        }
        let dotted = |path: &[Name]| path.iter().map(Name::as_str).collect::<Vec<_>>().join(".");
        let named = self.imports.iter().find_map(|import| match import {
            ImportItem::Named { path, alias, .. }
                if alias.as_ref().or(path.last()).map(Name::as_str) == Some(head) =>
            {
                Some(dotted(path))
            }
            _ => None,
        });
        let types = vlie_declaration_index::workspace_type_index(self.db);
        let declares = |package: &str| !types.lookup(package, head).is_empty();
        if named.is_some() || declares(self.package.trim_end_matches('.')) {
            return named;
        }
        self.imports.iter().find_map(|import| match import {
            ImportItem::Star { path } if declares(&dotted(path)) => {
                Some(format!("{}.{head}", dotted(path)))
            }
            _ => None,
        })
    }
}

/// Puts `files` into one compilation with the kotlinc options `options`.
pub(crate) fn compile(db: &mut TestDb, files: &[FileId], options: &[&str]) {
    let id = CompilationId {
        module: "project".into(),
        name: "main".into(),
    };
    let options: Vec<String> = options.iter().map(|o| (*o).to_owned()).collect();
    let compilation = Compilation {
        kotlinc: Some(Arc::new(KotlincOptions::parse(&options))),
        ..Default::default()
    };
    let compilations = FileCompilations::new(
        db.db(),
        files.iter().map(|file| (*file, id.clone())).collect(),
        BTreeMap::from([(id, compilation)]),
    );
    db.db_mut().set_file_compilations(compilations);
}

fn class_name(class: &ClassItem) -> &str {
    match &class.name {
        Some(name) => name.as_str(),
        None if class.kind == ClassKind::CompanionObject => "Companion",
        None => "?",
    }
}

fn header(class: &ClassItem, names: &Names<'_>) -> String {
    // `static` is no flag of a class file's own class.
    let flags = Modifiers(class.modifiers.0 & !Modifiers::STATIC.0);
    let keyword = match class.kind {
        ClassKind::Interface | ClassKind::AnnotationDecl => "interface",
        ClassKind::Enum | ClassKind::Record | ClassKind::Class => "class",
        other => panic!("{other:?} is no JVM class kind"),
    };
    let supertypes: Vec<String> = class
        .superclass
        .iter()
        .chain(class.interfaces.iter())
        .map(|t| render_type(t, names))
        .filter(|t| t != "Object")
        .collect();
    format!(
        "{}{keyword} {}{}{}{}",
        modifiers(class.visibility, flags),
        class_name(class),
        type_params(&class.type_params, names),
        if supertypes.is_empty() { "" } else { " : " },
        supertypes.join(", ")
    )
}

fn render_member(class: &ClassItem, member: &MemberItem, names: &Names<'_>) -> String {
    match member {
        MemberItem::Method(f) => render_method(f, names),
        MemberItem::Constructor(c) => format!(
            "{}{}({}){}",
            modifiers(c.visibility, c.modifiers),
            class_name(class),
            params(&c.params, names),
            throws(&c.throws, names),
        ),
        MemberItem::Field(f) => format!(
            "{}{} {}",
            modifiers(f.visibility, f.modifiers),
            render_type(&f.type_ref, names),
            f.name
        ),
        MemberItem::Nested(c) => format!("class {}", class_name(c)),
        MemberItem::EnumConstant(c) => {
            format!("public static final {} {}", class_name(class), c.name)
        }
        MemberItem::Initializer(_) => "-".to_owned(),
        MemberItem::Property(p) => format!("unprojected property {}", p.name),
        MemberItem::TypeAlias(a) => format!("unprojected alias {}", a.name),
    }
}

fn render_method(f: &FunctionItem, names: &Names<'_>) -> String {
    assert!(f.receiver_type.is_none(), "{}: a receiver is left", f.name);
    assert!(f.context_params.is_empty(), "{}: a context is left", f.name);
    let generic = type_params(&f.type_params, names);
    format!(
        "{}{}{}{} {}({}){}",
        modifiers(f.visibility, f.modifiers),
        generic,
        if generic.is_empty() { "" } else { " " },
        f.return_type
            .as_ref()
            .map_or_else(|| "?".to_owned(), |t| render_type(t, names)),
        f.name,
        params(&f.params, names),
        throws(&f.throws, names),
    )
}

/// The JVM's modifiers in `javap`'s order; Kotlin's own are left out.
fn modifiers(visibility: Visibility, modifiers: Modifiers) -> String {
    let mut text = String::from(match visibility {
        Visibility::Public => "public ",
        Visibility::Protected => "protected ",
        Visibility::Private => "private ",
        Visibility::PackagePrivate => "",
        Visibility::Internal => "internal ",
    });
    for (flag, word) in [
        (Modifiers::ABSTRACT, "abstract "),
        (Modifiers::DEFAULT, "default "),
        (Modifiers::STATIC, "static "),
        (Modifiers::FINAL, "final "),
    ] {
        if modifiers.contains(flag) {
            text.push_str(word);
        }
    }
    text
}

fn params(params: &[ParamItem], names: &Names<'_>) -> String {
    let last = params.len().saturating_sub(1);
    params
        .iter()
        .enumerate()
        .map(|(index, param)| {
            assert!(!param.has_default, "{}: a default is left", param.name);
            let text = render_type(&param.type_ref, names);
            // Only the last parameter makes a JVM method variable-arity.
            match text.strip_suffix("[]") {
                Some(element) if index == last && param.modifiers.contains(Modifiers::VARARG) => {
                    format!("{element}...")
                }
                _ => text,
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn throws(types: &[TypeRef], names: &Names<'_>) -> String {
    if types.is_empty() {
        return String::new();
    }
    format!(" throws {}", join(types, names, ", "))
}

fn type_params(params: &[TypeParam], names: &Names<'_>) -> String {
    if params.is_empty() {
        return String::new();
    }
    let params: Vec<String> = params
        .iter()
        .map(|p| {
            if p.bounds.is_empty() {
                p.name.to_string()
            } else {
                format!("{} extends {}", p.name, join(&p.bounds, names, " & "))
            }
        })
        .collect();
    format!("<{}>", params.join(", "))
}

fn join(types: &[TypeRef], names: &Names<'_>, separator: &str) -> String {
    types
        .iter()
        .map(|t| render_type(t, names))
        .collect::<Vec<_>>()
        .join(separator)
}

/// `ty` as `javap` writes it, without `java.lang.` and the file's own
/// names.
fn render_type(ty: &TypeRef, names: &Names<'_>) -> String {
    match ty {
        TypeRef::Primitive(primitive) => match primitive {
            PrimitiveType::Boolean => "boolean",
            PrimitiveType::Byte => "byte",
            PrimitiveType::Short => "short",
            PrimitiveType::Int => "int",
            PrimitiveType::Long => "long",
            PrimitiveType::Float => "float",
            PrimitiveType::Double => "double",
            PrimitiveType::Char => "char",
            PrimitiveType::Void => "void",
        }
        .to_owned(),
        TypeRef::Array { element, .. } => format!("{}[]", render_type(element, names)),
        TypeRef::Wildcard { bound: None } => "?".to_owned(),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, bound)),
        } => format!("? extends {}", render_type(bound, names)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, bound)),
        } => format!("? super {}", render_type(bound, names)),
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            ..
        } => {
            let mut text = String::new();
            for (index, segment) in qualifier.iter().chain([name]).enumerate() {
                if index == 0 {
                    text = names
                        .resolve(segment.as_str())
                        .unwrap_or_else(|| segment.to_string());
                } else {
                    text.push('.');
                    text.push_str(segment.as_str());
                }
                if let Some(args) = qualifier_args.get(index) {
                    text.push_str(&type_args_text(args, names));
                }
            }
            text.push_str(&type_args_text(type_args, names));
            if !names.package.is_empty()
                && let Some(rest) = text.strip_prefix(names.package.as_str())
            {
                return rest.to_owned();
            }
            // `java.lang.annotation.Annotation` keeps its package.
            if let Some(rest) = text.strip_prefix("java.lang.")
                && rest.starts_with(char::is_uppercase)
            {
                return rest.to_owned();
            }
            text
        }
        TypeRef::Error => "<error>".to_owned(),
        other => format!("unprojected {other:?}"),
    }
}

fn type_args_text(args: &[TypeRef], names: &Names<'_>) -> String {
    if args.is_empty() {
        String::new()
    } else {
        format!("<{}>", join(args, names, ", "))
    }
}
