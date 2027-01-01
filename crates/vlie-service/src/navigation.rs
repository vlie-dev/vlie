// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Go to definition (SPC-0280): from the name at an offset to the
//! declaration it names.
//!
//! The answer comes from results the analysis already has. Inside a body,
//! inference records a definition for every call, path, field access and
//! method reference, and the body's source map leads from the offset to the
//! expression. In a declaration header or an import, the qualified name at
//! the offset resolves in the enclosing class scope, as JLS §6.5.5.1 orders
//! it, as does an annotation's name and a class literal among its
//! arguments, and an annotation element's name names the annotation type's
//! method. On a declaration's own name, the declaration is its own
//! definition.

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_hir::DefKind;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, VlieDatabase};

pub use vlie_analysis::navigation::*;

use crate::callables::CallableTarget;

/// Where a navigation request leads: a declaration in a workspace file, or
/// one in a library class's read-only document (ADR-0448).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// A declaration in a workspace file.
    Workspace(NavTarget),
    /// A declaration in a library or JDK class.
    Library(crate::library::LibraryLocation),
}

/// The definitions of the name at `offset` in `file`, empty when the
/// offset is on no name or the name resolves to nothing declared in the
/// workspace or a library.
pub fn definition(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    let imported = imported_declarations(db, file, offset);
    if !imported.is_empty() {
        return imported;
    }
    destinations(db, file, lookup_symbols(db, file, offset, true))
}

/// Where `symbols`, named in `file`, are declared, each place once.
fn destinations<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    symbols: impl IntoIterator<Item = DefKind<'db>>,
) -> Vec<Destination> {
    let from = Some(file.file_id(db));
    let mut seen = FxHashSet::default();
    symbols
        .into_iter()
        .filter_map(|symbol| destination(db, from, &symbol))
        .filter(|found| seen.insert(destination_key(found)))
        .collect()
}

#[derive(Hash, PartialEq, Eq)]
enum DestinationKey {
    Workspace(NavTarget),
    Library(
        String,
        TextRange,
        TextRange,
        Option<crate::symbol::SymbolId>,
    ),
}

fn destination_key(destination: &Destination) -> DestinationKey {
    match destination {
        Destination::Workspace(target) => DestinationKey::Workspace(target.clone()),
        Destination::Library(location) => DestinationKey::Library(
            location.document.path(),
            location.full_range,
            location.focus_range,
            location.symbol.clone(),
        ),
    }
}

/// Where `kind` is declared: its source declaration, or else its
/// declaration in the document of the library class's copy the compilation
/// of `from`, the requesting file, reads (ADR-0571).
pub fn destination(
    db: &dyn Db,
    from: Option<vlie_salsa::FileId>,
    kind: &DefKind<'_>,
) -> Option<Destination> {
    let view = from.map_or(vlie_def::ClassViewKey::POOL, |file| {
        vlie_def::ClassViewKey::of_file(db, file).declared()
    });
    destination_in(db, view, kind)
}

/// The destination of a symbol in the view that supplied its member index.
pub(crate) fn destination_in<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    kind: &DefKind<'db>,
) -> Option<Destination> {
    let found = def_target(db, kind)
        .map(Destination::Workspace)
        .or_else(|| crate::library::library_location_in(db, view, kind).map(Destination::Library));
    // A constructor no declaration writes, a class's implicit one, is
    // declared by its class.
    match (found, kind) {
        (None, DefKind::Constructor(member)) => {
            destination_in(db, view, &DefKind::Type(member.owner))
        }
        (found, _) => found,
    }
}

/// Recover the declaration represented by a workspace navigation result.
/// A local class is found at its name. The focus of an anonymous class names
/// its supertype, so the complete declaration range also participates in
/// identifying it.
pub fn declaration_for_target<'db>(db: &'db VlieDatabase, nav: &NavTarget) -> Option<DefKind<'db>> {
    let file = db.lookup_file(nav.file)?;
    if let Some(symbol) = symbols_at(db, file, nav.focus_range.start())
        .into_iter()
        .find(|symbol| def_target(db, symbol).as_ref() == Some(nav))
    {
        return Some(symbol);
    }
    let body_classes = [nav.focus_range.start(), nav.full_range.start()]
        .into_iter()
        .filter_map(|offset| crate::hierarchy::body_class_at(db, file, offset));
    unnamed_companion_at(db, file, nav.full_range.start())
        .into_iter()
        .chain(body_classes)
        .map(DefKind::Type)
        .find(|symbol| def_target(db, symbol).as_ref() == Some(nav))
}

/// Every declaration the import whose last name is at `offset` imports: the
/// class of the name, the members of a class, and in Kotlin the typealias
/// and each top-level function and property. Empty anywhere else.
fn imported_declarations(db: &dyn Db, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let Some(token) = identifier_at(&root, offset) else {
        return Vec::new();
    };
    let Some(segments) = import_ending_at(&token) else {
        return Vec::new();
    };
    let [qualifier @ .., _] = &segments[..] else {
        return Vec::new();
    };
    let name = vlie_parser::identifier_name(token.text());
    let top_level = imported_top_level(db, file, qualifier, name);
    let alias = imported_nested_alias(db, file, qualifier, name);
    // The import denotes the alias declaration, even when its type expands to a class.
    let aliased = alias.is_some()
        || top_level
            .iter()
            .any(|t| matches!(t, CallableTarget::TypeAlias(_)));
    let class = resolve_segments(db, file, &segments, &[]).filter(|_| !aliased);
    let members = imported_class_members(db, file, qualifier, name);
    let top_level = top_level
        .into_iter()
        .map(|target| callable_symbol(db, file, target));
    let symbols = class.map(DefKind::Type).into_iter().chain(members);
    destinations(db, file, symbols.chain(top_level).chain(alias))
}

/// Every type and member declaration of `file` by the range of its name, as
/// [`declared_here`] finds one, in one walk over the file.
pub(crate) fn declared_names<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> FxHashMap<TextRange, DefKind<'db>> {
    let parse = vlie_parser::queries::diet_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_def::declaration_nodes(&root, file.language(db));
    let view = symbol_view(db, file);
    let here = vlie_salsa::declaring_file(db, file.file_id(db));
    let mut out = FxHashMap::default();
    let mut owners = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        if node.kind() == SyntaxKind::KT_TYPEALIAS_DECL {
            let location = vlie_def::SourceLocation {
                file: here,
                ast_id: vlie_def::FileAstId(index as u32),
            };
            if let Some(name) = header_name(node)
                && let Some(symbol) = declared_at(db, file, &location, node)
            {
                out.insert(name.text_range(), symbol);
            }
            continue;
        }
        if !is_type_declaration(node.kind()) {
            continue;
        }
        let Some(tid) = source_type(db, file, node) else {
            continue;
        };
        let declares = type_decl(db, view, tid)
            .source_location(db)
            .is_some_and(|l| l.file == here && l.ast_id.0 as usize == index);
        if declares {
            if let Some(name) = header_name(node) {
                out.insert(name.text_range(), DefKind::Type(tid));
            }
            owners.push((tid, Some(node)));
        }
    }
    owners.extend(vlie_def::source_facade(db, file).map(|facade| (facade, None)));
    for (owner, class) in owners {
        let mut parameters: FxHashMap<SmolStr, SyntaxToken> = FxHashMap::default();
        for token in class
            .into_iter()
            .flat_map(header_parameters)
            .filter_map(|parameter| header_name(&parameter))
        {
            let name = vlie_parser::identifier_name(token.text()).into();
            parameters.entry(name).or_insert(token);
        }
        for member in type_decl(db, view, owner).members(db).iter() {
            let stored = matches!(
                member.kind,
                vlie_def::MemberDeclKind::Field { .. } | vlie_def::MemberDeclKind::Property { .. }
            );
            let parameter = parameters.get(member.name.as_str()).filter(|_| stored);
            let name = parameter.cloned().or_else(|| {
                let location = member.source_location.as_ref().filter(|l| l.file == here)?;
                let node = nodes.get(location.ast_id.0 as usize)?;
                // A member a class implies shares its location or its
                // parameter's, and has no name of its own.
                (!is_type_declaration(node.kind()) && node.kind() != SyntaxKind::KT_CLASS_PARAM)
                    .then(|| crate::structure::name_token(node, member.name.as_str()))?
            });
            if let Some(name) = name {
                out.entry(name.text_range())
                    .or_insert_with(|| crate::symbol::member_symbol(owner, member));
            }
        }
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Arc;
    use vlie_common::Language;
    use vlie_salsa::TestDb;

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        let start = text.match_indices(needle).nth(nth).unwrap().0;
        TextSize::from(start as u32)
    }

    fn target_text<'a>(text: &'a str, targets: &[Destination]) -> Vec<&'a str> {
        targets
            .iter()
            .map(|t| match t {
                Destination::Workspace(t) => &text[t.focus_range],
                Destination::Library(_) => "<library>",
            })
            .collect()
    }

    /// REQ-1449, ADR-0686: go to definition on a getter a processor plugin
    /// added lands on the field it was made from.
    #[test]
    fn a_plugin_getter_leads_to_its_field() {
        let text = "package p;\nimport lombok.Getter;\n@Getter\nclass Box {\n    private int size;\n    int f() { return getSize(); }\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        db.seal_workspace();
        let sources = vlie_starlark::StarlarkHost::bundled_sources();
        let enable = std::iter::once(smol_str::SmolStr::new("lombok")).collect();
        let host = vlie_starlark::StarlarkHost::from_sources(&sources).unwrap();
        db.db_mut()
            .set_extension_host(std::sync::Arc::new(host), enable, Default::default());
        let found = definition(db.db(), file, at(text, "getSize", 0));
        assert_eq!(target_text(text, &found), ["size"], "{found:?}");
        assert!(matches!(
            crate::rename::prepare_rename(db.db(), file, at(text, "getSize", 0)),
            Err(crate::rename::RenameError::NotRenamable { .. })
        ));
    }

    /// Every declarator of a Java field is the symbol its uses name, not
    /// only the first.
    #[test]
    fn a_later_declarator_is_its_own_symbol() {
        let java = "package p;\nclass C {\n  int first, second;\n  int f() { return second; }\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(java);
        db.seal_workspace();
        let declared = symbol_at(db.db(), file, at(java, "second", 0));
        assert!(matches!(declared, Some(DefKind::Field(_))));
        assert!(declared == symbol_at(db.db(), file, at(java, "second", 1)));
        assert!(declared != symbol_at(db.db(), file, at(java, "first", 0)));
    }

    /// BUG-0941: a member of a companion object declared without a name is
    /// a member of `Companion`, which Kotlin and the item tree name it, so
    /// its declaration is its symbol.
    #[test]
    fn a_member_of_an_unnamed_companion_is_its_own_symbol() {
        let kt = "package p\nclass P {\n  companion object {\n    const val ID = 1\n    \
                  fun make() = 2\n  }\n  fun use() = P.make()\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/p/P.kt", kt, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        assert!(matches!(
            symbol_at(db.db(), file, at(kt, "ID", 0)),
            Some(DefKind::Property(_))
        ));
        let declared = symbol_at(db.db(), file, at(kt, "make", 0));
        assert!(matches!(declared, Some(DefKind::Function(_))));
        assert!(declared == symbol_at(db.db(), file, at(kt, "make", 1)));
    }

    /// BUG-0942: a Kotlin destructured variable is a symbol at its own name,
    /// the same one its uses name.
    #[test]
    fn a_destructured_variable_is_its_own_symbol() {
        let kt = "package p\nclass Two(val x: Int, val y: Int) {\n  operator fun component1() = x\n  \
                  operator fun component2() = y\n}\nfun g(t: Two): Int {\n  val (a, b) = t\n  return a + b\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/p/G.kt", kt, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        for (declared, used) in [
            (at(kt, "a,", 0), at(kt, "a +", 0)),
            (at(kt, "b)", 0), at(kt, "b\n", 0)),
        ] {
            let symbol = symbol_at(db.db(), file, declared);
            assert!(
                matches!(symbol, Some(DefKind::Local { .. })),
                "{declared:?}"
            );
            assert!(symbol == symbol_at(db.db(), file, used), "{used:?}");
        }
    }

    fn focus_start(targets: &[Destination]) -> TextSize {
        match &targets[0] {
            Destination::Workspace(t) => t.focus_range.start(),
            Destination::Library(l) => panic!("a library target: {l:?}"),
        }
    }

    /// BUG-0921: a declaration's whole range starts at its first token, not
    /// at the blank lines and comments' trivia before it (REQ-9928).
    #[test]
    fn a_target_range_starts_at_the_declaration() {
        let text = "class A {\n\n\n  void run() {}\n  void f() { run(); }\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "run", 1));
        let Destination::Workspace(target) = &targets[0] else {
            panic!("a library target");
        };
        assert_eq!(&text[target.full_range], "void run() {}");
    }

    #[test]
    fn a_local_goes_to_its_declaration() {
        let text = "class A { int f() { int count = 1; return count + 1; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "count", 1));
        assert_eq!(targets.len(), 1, "{targets:?}");
        assert_eq!(focus_start(&targets), at(text, "count", 0));
    }

    #[test]
    fn a_call_goes_to_the_method_and_an_argument_does_not() {
        let text = "class A { int g(int v) { return v; } int f() { int x = 2; return g(x); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let to_g = definition(db.db(), file, at(text, "g(", 1));
        assert_eq!(target_text(text, &to_g), ["g"]);
        assert_eq!(focus_start(&to_g), at(text, "g(", 0));
        let to_x = definition(db.db(), file, at(text, "x)", 0));
        assert_eq!(focus_start(&to_x), at(text, "x =", 0));
    }

    #[test]
    fn a_type_in_a_header_goes_to_its_class() {
        let text = "class B {}\nclass A { B field; B make() { return null; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "B field", 0));
        assert_eq!(target_text(text, &targets), ["B"]);
        assert_eq!(focus_start(&targets), at(text, "B {}", 0));
    }

    /// A class's member types are not in scope in its header, so a name
    /// there goes past a nested namesake, or to the class's type parameter,
    /// and a name only a nested class declares names nothing there.
    #[test]
    fn a_header_name_goes_past_a_nested_namesake() {
        let java = "package j;\ninterface N {}\n\
                    class A implements N { enum N { X } N body; }\n\
                    class C implements M { interface M {} }";
        let kt = "package k\nclass Filler\ninterface N\nclass T\nopen class B<X>\n\
                  class A<T> : B<T>(), N { enum class N { X }\n val body: N? = null }\n\
                  class C : M { interface M\n val own: M? = null }";
        let mut db = TestDb::new();
        let (j, j_id) = db.add_file_at("src/j/A.java", java, Language::Java);
        let (k, k_id) = db.add_file_at("src/k/A.kt", kt, Language::Kotlin);
        db.seal_workspace();
        // The file and the focus start of the one definition of the name
        // at the `nth` `used`.
        let goes_to = |file, text: &str, used, nth| {
            let targets = definition(db.db(), file, at(text, used, nth));
            match targets.as_slice() {
                [Destination::Workspace(t)] => Some((t.file, t.focus_range.start())),
                [] => None,
                _ => panic!("{used}: {targets:?}"),
            }
        };
        assert_eq!(
            goes_to(j, java, "N { enum", 0),
            Some((j_id, at(java, "N {}", 0)))
        );
        assert_eq!(
            goes_to(j, java, "N body", 0),
            Some((j_id, at(java, "N { X", 0)))
        );
        assert_eq!(goes_to(j, java, "M { interface", 0), None);
        assert_eq!(
            goes_to(k, kt, "N { enum", 0),
            Some((k_id, at(kt, "N\nclass T", 0)))
        );
        assert_eq!(goes_to(k, kt, "N? =", 0), Some((k_id, at(kt, "N { X", 0))));
        assert_eq!(goes_to(k, kt, "T>()", 0), Some((k_id, at(kt, "T> :", 0))));
        assert_eq!(goes_to(k, kt, "M { interface", 0), None);

        let uses = |file, text: &str, declared, nth| -> Vec<TextSize> {
            let symbol = symbol_at(db.db(), file, at(text, declared, nth)).unwrap();
            crate::references::find_references(db.db(), &symbol, false)
                .iter()
                .map(|r| r.range.start())
                .collect()
        };
        assert_eq!(uses(j, java, "M {}", 0), []);
        assert_eq!(uses(k, kt, "M\n val own", 0), [at(kt, "M? =", 0)]);
    }

    #[test]
    fn companion_classifiers_resolve_in_headers_and_references() {
        let text = "interface `Compiler` {\n\
            fun invoke(): Result\n\
            companion object { sealed interface Result { class Inner : Result } }\n\
            class Outer : Result\n}\n\
            interface HeaderTarget\n\
            class HeaderOwner { companion object : HeaderTarget { class HeaderTarget } }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let declaration = at(text, "Result", 1);
        for occurrence in [0, 2, 3] {
            let targets = definition(db.db(), file, at(text, "Result", occurrence));
            assert_eq!(focus_start(&targets), declaration, "{targets:?}");
        }
        let symbol = symbol_at(db.db(), file, declaration).unwrap();
        let DefKind::Type(result) = symbol else {
            panic!("expected a type declaration for Result");
        };
        for name in ["Inner", "Outer"] {
            let Some(DefKind::Type(child)) = symbol_at(db.db(), file, at(text, name, 0)) else {
                panic!("expected a type declaration for {name}");
            };
            assert_eq!(
                vlie_resolve::resolved_interfaces(db.db(), child).as_ref(),
                [result]
            );
        }
        let targets = definition(db.db(), file, at(text, "HeaderTarget", 1));
        assert_eq!(
            focus_start(&targets),
            at(text, "HeaderTarget", 0),
            "{targets:?}"
        );
        let mut uses: Vec<TextSize> = crate::references::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        uses.sort_unstable();
        assert_eq!(uses, [0, 2, 3].map(|n| at(text, "Result", n)));
    }

    /// BUG-0906: a request over every declaration of a file, such as code
    /// lenses, finds the file's declarations once, not once per
    /// declaration.
    #[test]
    fn declaration_lookups_walk_the_file_once() {
        let methods: String = (0..50)
            .map(|i| format!("  int m{i}() {{ return m{}(); }}\n", i.max(1) - 1))
            .collect();
        let text = format!("class A {{\n{methods}}}");
        let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let file = db.add_java(&text).0;
        db.seal_workspace();
        *logs.lock() = Some(Vec::new());
        let lenses = crate::lenses::code_lenses(db.db(), file);
        assert!(lenses.len() >= 50, "{}", lenses.len());
        let ran = logs.lock().take().unwrap();
        let walks = ran
            .iter()
            .filter(|event| event.contains("declaration_spans"))
            .count();
        assert_eq!(walks, 1, "{ran:?}");
    }

    /// BUG-0836: a field initializer, an initializer block and the members
    /// of an anonymous class are bodies like a method's, so a name in them
    /// resolves and counts as a reference.
    #[test]
    fn names_in_initializers_and_anonymous_classes_resolve() {
        let text = "class A {\n  static int base() { return 1; }\n  int count = base();\n  \
                    { count = base(); }\n  Runnable r = new Runnable() { public void run() { base(); } };\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for n in 1..4 {
            let targets = definition(db.db(), file, at(text, "base", n));
            assert_eq!(focus_start(&targets), at(text, "base", 0), "use {n}");
        }
        let symbol = symbol_at(db.db(), file, at(text, "base", 0)).unwrap();
        let uses: Vec<TextSize> = crate::references::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        assert_eq!(
            uses,
            (1..4).map(|n| at(text, "base", n)).collect::<Vec<_>>()
        );
    }

    /// A Kotlin parameter's default value and a property's accessor are
    /// bodies too, a secondary constructor's and a nested class's included.
    #[test]
    fn names_in_kotlin_default_values_and_accessors_resolve() {
        let text = "fun base() = 1\nfun f(p: Int = base()) = p\nval top: Int get() = base()\n\
                    class C(a: Int = base()) {\n  constructor(b: Int, c: Int = base()) : this(b)\n  \
                    class N { var x: Int\n    get() = base()\n    set(v) { base() } }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for n in 1..=6 {
            let targets = definition(db.db(), file, at(text, "base", n));
            assert_eq!(focus_start(&targets), at(text, "base", 0), "use {n}");
        }
        let symbol = symbol_at(db.db(), file, at(text, "base", 0)).unwrap();
        let uses: Vec<TextSize> = crate::references::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        assert_eq!(
            uses,
            (1..=6).map(|n| at(text, "base", n)).collect::<Vec<_>>()
        );
    }

    /// A Kotlin operator is a use of the function it calls, so go to
    /// definition on an operand still reads the operand alone.
    #[test]
    fn a_kotlin_operator_leaves_its_operands_their_own_definitions() {
        let text = "class V { operator fun plus(o: V) = o }\nfun f(x: V, y: V) = x + y\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for name in ["x", "y"] {
            let declared = at(text, &format!("{name}: V"), 0);
            let used = at(text, "x + y", 0) + TextSize::from(if name == "x" { 0 } else { 4 });
            assert_eq!(focus_start(&definition(db.db(), file, used)), declared);
        }
    }

    /// Definition, hover and find references on the `use_nth` occurrence of
    /// `name` all reach the declaration at its first occurrence.
    fn assert_name_resolves(
        db: &mut TestDb,
        file: SourceFile,
        text: &str,
        name: &str,
        hover_text: &str,
        uses: &[usize],
    ) {
        db.seal_workspace();
        let declared = at(text, name, 0);
        for &n in uses {
            let offset = at(text, name, n);
            let targets = definition(db.db(), file, offset);
            assert!(!targets.is_empty(), "no definition of `{name}` use {n}");
            assert_eq!(focus_start(&targets), declared, "definition of use {n}");
            let hover = crate::hover::hover(db.db(), file, offset)
                .unwrap_or_else(|| panic!("no hover for use {n}"));
            assert!(
                hover.markdown.contains(hover_text),
                "hover of use {n}: {hover:?}"
            );
        }
        let symbol = symbol_at(db.db(), file, declared).unwrap();
        let found: Vec<TextSize> = crate::references::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        for &n in uses {
            assert!(
                found.contains(&at(text, name, n)),
                "reference {n} of `{name}` in {found:?}"
            );
        }
    }

    /// REQ-8606: a field used in an instance initializer block, a static
    /// initializer and a lambda in a field initializer resolves.
    #[test]
    fn java_fields_resolve_inside_initializers() {
        let cases = [
            ("class A { int count; { count = 1; } }", "count"),
            (
                "class A { static int count; static { count = 1; } }",
                "count",
            ),
            (
                "class A { int count; Runnable r = () -> { count = 2; }; }",
                "count",
            ),
        ];
        for (text, name) in cases {
            let mut db = TestDb::new();
            let file = db.add_java(text).0;
            assert_name_resolves(&mut db, file, text, name, "count", &[1]);
        }
    }

    /// REQ-8606: a constructor parameter used in a Kotlin property
    /// initializer and a property used in an `init` block resolve, and so
    /// does a top-level property used in another's initializer.
    #[test]
    fn kotlin_names_resolve_inside_initializers() {
        let class = "class A(seed: Int) {\n    var count = seed\n    init { count = seed + 1 }\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(class).0;
        assert_name_resolves(&mut db, file, class, "seed", "val seed: Int", &[1, 2]);
        let mut db = TestDb::new();
        let file = db.add_kotlin(class).0;
        assert_name_resolves(&mut db, file, class, "count", "count", &[1]);
        let header = "class B(var total: Int) { init { total = 1 } }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(header).0;
        assert_name_resolves(&mut db, file, header, "total", "total", &[1]);
        let top = "val base = 1\nval next = base + 1";
        let mut db = TestDb::new();
        let file = db.add_kotlin(top).0;
        assert_name_resolves(&mut db, file, top, "base", "base", &[1]);
        let sibling = "class P { val first = 1; val second = first + 1 }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(sibling).0;
        assert_name_resolves(&mut db, file, sibling, "first", "first", &[1]);
    }

    /// REQ-8606: a property used in an `init` block is the property, not a
    /// member extension property of the same name.
    #[test]
    fn a_property_in_an_init_block_is_not_a_same_named_extension() {
        let text = "class Ext {\n    val String.count: Int get() = 1\n    var count = 0\n    \
                    init { count = 2 }\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let declared = at(text, "count", 1);
        let targets = definition(db.db(), file, at(text, "count", 2));
        assert_eq!(focus_start(&targets), declared);
        let symbol = symbol_at(db.db(), file, declared).unwrap();
        let found: Vec<TextSize> = crate::references::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        assert_eq!(found, [at(text, "count", 2)]);
    }

    /// JLS 8.10.3: a record's header declares the record's name and, by
    /// each component, a field and an accessor.
    #[test]
    fn a_record_and_its_implied_members_go_to_the_header() {
        let text = "record Pt(int x, int y) { int sum() { return x + y(); } }\n\
                    class U { Pt make() { return new Pt(1, 2); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let to_record = definition(db.db(), file, at(text, "Pt", 2));
        assert_eq!(focus_start(&to_record), at(text, "Pt", 0));
        let to_field = definition(db.db(), file, at(text, "x +", 0));
        assert_eq!(focus_start(&to_field), at(text, "x", 0));
        let to_accessor = definition(db.db(), file, at(text, "y()", 0));
        assert_eq!(target_text(text, &to_accessor), ["y"]);
        assert_eq!(focus_start(&to_accessor), at(text, "y", 0));
    }

    /// REQ-8606: an import's member, `import static p.Util.pad;`, goes to
    /// the member.
    #[test]
    fn a_static_import_goes_to_its_member() {
        let util = "package p;\npublic class Util { public static int pad(int n) { return n; } }";
        let user = "package q;\nimport static p.Util.pad;\nclass U { int f() { return pad(1); } }";
        let mut db = TestDb::new();
        let util_id = db
            .add_file_at("p/Util.java", util, vlie_salsa::Language::Java)
            .1;
        let user_file = db
            .add_file_at("q/U.java", user, vlie_salsa::Language::Java)
            .0;
        db.seal_workspace();
        let targets = definition(db.db(), user_file, at(user, "pad", 0));
        match &targets[..] {
            [Destination::Workspace(t)] => {
                assert_eq!(
                    (t.file, t.focus_range.start()),
                    (util_id, at(util, "pad", 0))
                );
            }
            other => panic!("{other:?}"),
        }
    }

    /// The offset in the last name of the first `needle` in `text`.
    fn end_of(text: &str, needle: &str) -> TextSize {
        TextSize::try_from(text.find(needle).unwrap() + needle.len()).unwrap()
    }

    /// REQ-8606: a Kotlin import of a top-level function, extension or
    /// property goes to its declaration, in source and in a library. A private
    /// function is no import's target.
    #[test]
    fn a_kotlin_import_goes_to_its_top_level_declaration() {
        let util = "package p\nfun pad(n: Int) = n\nval String.dotted get() = 1\n\
                    val width = 2\nprivate fun hidden() {}\n";
        let user = "package q\nimport p.pad\nimport p.dotted\nimport p.width as w\n\
                    import p.hidden\nimport lib.calls.shout\n\
                    import lib.calls.version\nimport other.pad\n";
        let mut db = TestDb::new();
        let util_id = db.add_kotlin(util).1;
        let user_file = db.add_kotlin(user).0;
        db.seal_workspace();
        crate::callables::tests::use_fixture_archives(&mut db);
        for (import, declaration) in [
            ("import p.pad", "fun pad"),
            ("import p.dotted", "val String.dotted"),
            ("import p.width", "val width"),
        ] {
            let targets = definition(db.db(), user_file, end_of(user, import));
            let [Destination::Workspace(target)] = &targets[..] else {
                panic!("{import}: {targets:?}");
            };
            let found = (target.file, target.focus_range.end());
            assert_eq!(found, (util_id, end_of(util, declaration)), "{import}");
        }
        for (import, name) in [
            ("import lib.calls.shout", "shout"),
            ("import lib.calls.version", "version"),
        ] {
            let targets = definition(db.db(), user_file, end_of(user, import));
            let [Destination::Library(target)] = &targets[..] else {
                panic!("{import}: {targets:?}");
            };
            assert_eq!(&target.document.text[target.focus_range], name, "{import}");
            // The declaration in the document is the symbol the import names.
            let (there, _) = crate::library::library_symbol_at(
                db.db(),
                &target.document,
                target.focus_range.start(),
            )
            .expect("a symbol at the declaration");
            let here = symbol_at(db.db(), user_file, end_of(user, import));
            assert!(Some(there) == here, "{import}");
        }
        for import in ["import p.hidden", "import other.pad"] {
            let targets = definition(db.db(), user_file, end_of(user, import));
            assert!(targets.is_empty(), "{import}: {targets:?}");
        }
    }

    /// The declarations the name `import` imports goes to, each as its first
    /// line in its document, over the files `declaring` and the fixture
    /// archives.
    fn imported(declaring: &[(&str, Language)], import: &str, language: Language) -> Vec<String> {
        let mut db = TestDb::new();
        for (text, language) in declaring {
            db.add_file_lang(text, *language);
        }
        let end = if language == Language::Java { ";" } else { "" };
        let user = format!("package q{end}\n{import}{end}\n");
        let file = db.add_file_lang(&user, language).0;
        db.seal_workspace();
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../vlie-stubs/tests/fixtures/");
        let archives = [
            "stdlib-slice.jar",
            "kotlin-callables.jar",
            "kotlin-renamed-facade.jar",
        ];
        crate::callables::tests::use_archives(
            &mut db,
            archives.map(|jar| std::path::Path::new(fixtures).join(jar)),
        );
        let line = |text: &str, range: TextRange| {
            let line = text[range].lines().next().unwrap_or_default();
            line.to_owned()
        };
        let name = import.split(" as ").next().unwrap_or(import);
        definition(db.db(), file, end_of(&user, name))
            .iter()
            .map(|target| match target {
                Destination::Workspace(target) => {
                    let source = db.db().lookup_file(target.file).unwrap();
                    line(source.content(db.db()), target.full_range)
                }
                Destination::Library(target) => line(&target.document.text, target.full_range),
            })
            .collect()
    }

    /// REQ-8606: an import goes to everything it imports: the class of the
    /// name and each overload of a function, in every file and archive, a
    /// property among them, and each overload of an object's member or of a
    /// static of a Java class that the file can use.
    #[test]
    fn an_import_goes_to_every_declaration_of_its_name() {
        let first = "package lib.calls\nclass launch\nfun launch(a: String) {}\n";
        let second = "package lib.calls\nfun launch(b: Long) {}\nval launch = 1\n\
                      private fun launch(hidden: Int) {}\n";
        let kotlin = Language::Kotlin;
        assert_eq!(
            imported(
                &[(first, kotlin), (second, kotlin)],
                "import lib.calls.launch",
                kotlin
            ),
            [
                "class launch",
                "fun launch(a: String) {}",
                "fun launch(b: Long) {}",
                "val launch = 1",
                "fun launch(count: Int): Int",
            ]
        );
        assert_eq!(
            imported(&[], "import lib.tools.pick as choose", kotlin).len(),
            5
        );
        let object = "package p\nobject Tools { fun go(a: Int) {}\nfun go(b: String) {} }\n";
        assert_eq!(
            imported(&[(object, kotlin)], "import p.Tools.go", kotlin),
            ["fun go(a: Int) {}", "fun go(b: String) {}"]
        );
        let java = "package p; public class Util {\npublic static void go(int a) {}\n\
                    public static void go(long b) {}\nvoid go() {}\nstatic void go(char c) {}\n}";
        assert_eq!(
            imported(
                &[(java, Language::Java)],
                "import static p.Util.go",
                Language::Java
            ),
            [
                "public static void go(int a) {}",
                "public static void go(long b) {}"
            ]
        );
    }

    /// REQ-8606: an import of a typealias goes to the alias, in source and in
    /// a library, and not to the class it names.
    #[test]
    fn an_import_of_a_typealias_goes_to_the_alias() {
        let kotlin = Language::Kotlin;
        let alias = "package p\nclass Row\ntypealias Rows = Row\nfun Rows() = Row()\n";
        assert_eq!(
            imported(&[(alias, kotlin)], "import p.Rows", kotlin),
            ["fun Rows() = Row()", "typealias Rows = Row"]
        );
        assert_eq!(
            imported(&[], "import lib.calls.Names", kotlin),
            ["typealias Names = List<String>"]
        );
        assert_eq!(
            imported(&[], "import lib.calls.HiddenNames", kotlin),
            [""; 0]
        );
    }

    /// REQ-8606: a for-each variable has no syntax pointer, only the range
    /// of its name, and its uses still go there.
    #[test]
    fn a_for_each_variable_goes_to_its_declaration() {
        let text = "class A { int f(int[] xs) { int s = 0; for (int each : xs) { s += each; } return s; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "each", 1));
        assert_eq!(focus_start(&targets), at(text, "each", 0));
    }

    /// REQ-8606: a class's type parameter is a type, so its uses go to its
    /// declaration. A method's own one of the same name hides it, and has
    /// no symbol yet, because `DefKind::TypeParam` names only a class's.
    #[test]
    fn a_class_type_parameter_goes_to_its_declaration() {
        let text = "class A<T> { T get(T v) { T x = v; return x; } <T> T id(T u) { return u; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for n in 1..4 {
            let targets = definition(db.db(), file, at(text, "T", n));
            assert_eq!(focus_start(&targets), at(text, "T", 0), "T use {n}");
        }
        assert!(definition(db.db(), file, at(text, "T u", 0)).is_empty());
    }

    #[test]
    fn a_generic_method_is_named_after_its_type_parameters() {
        let text = "class A { <T> T pick(T a) { return a; } int f() { pick(1); return 0; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "pick", 1));
        assert_eq!(target_text(text, &targets), ["pick"]);
        assert_eq!(focus_start(&targets), at(text, "pick", 0));
    }

    /// REQ-1332: a class literal names its class, the last segment of a
    /// qualified one included, and an array's class literal its element
    /// class.
    #[test]
    fn a_class_literal_goes_to_its_class() {
        let text = "class Foo { static class Bar {} }\n\
                    class A { Object f() { Object a = Foo.class; Object b = Foo.Bar.class; return Foo[].class; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for (use_at, declared_at) in [
            (at(text, "Foo.class", 0), at(text, "Foo", 0)),
            (at(text, "Bar.class", 0), at(text, "Bar", 0)),
            (at(text, "Foo[]", 0), at(text, "Foo", 0)),
        ] {
            let targets = definition(db.db(), file, use_at);
            assert_eq!(targets.len(), 1, "{use_at:?}: {targets:?}");
            assert_eq!(focus_start(&targets), declared_at, "{use_at:?}");
        }
    }

    /// REQ-1332: each type segment of a qualified name in an expression
    /// names its type, `Inner` in `Outer.Inner.CONST` included, whether the
    /// qualifier is a type or a package.
    #[test]
    fn each_type_segment_of_a_qualified_name_goes_to_its_type() {
        let outer = "package p;\npublic class Outer { public static class Inner { public static final int CONST = 1; } }";
        let user = "package q;\nimport p.Outer;\nclass U {\n  int f() { return Outer.Inner.CONST; }\n  \
                    int g() { return p.Outer.Inner.CONST; }\n}";
        let mut db = TestDb::new();
        let outer_id = db
            .add_file_at("p/Outer.java", outer, vlie_salsa::Language::Java)
            .1;
        let user_file = db
            .add_file_at("q/U.java", user, vlie_salsa::Language::Java)
            .0;
        db.seal_workspace();
        for (use_at, declared_at) in [
            (at(user, "Outer.Inner", 0), at(outer, "Outer", 0)),
            (at(user, "Inner.CONST", 0), at(outer, "Inner", 0)),
            (at(user, "CONST", 0), at(outer, "CONST", 0)),
            (at(user, "Outer.Inner", 1), at(outer, "Outer", 0)),
            (at(user, "Inner.CONST", 1), at(outer, "Inner", 0)),
        ] {
            match &definition(db.db(), user_file, use_at)[..] {
                [Destination::Workspace(t)] => {
                    assert_eq!((t.file, t.focus_range.start()), (outer_id, declared_at));
                }
                other => panic!("{use_at:?}: {other:?}"),
            }
        }
    }

    /// REQ-1332: a JDK type named by a class literal or as the qualifier of
    /// a nested type has a definition. Skipped on a machine without a JDK.
    #[test]
    fn jdk_types_named_in_an_expression_have_a_definition() {
        let text = "import java.util.Map;\n\
                    class A { Object f() { Object m = Map.class; return Thread.State.NEW; } }";
        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        for (use_at, fqn) in [
            (at(text, "Map.class", 0), "java.util.Map"),
            (at(text, "State", 0), "java.lang.Thread.State"),
        ] {
            match symbol_at(db.db(), file, use_at) {
                Some(DefKind::Type(tid)) => assert_eq!(tid.fqn(db.db()).display(), fqn),
                _ => panic!("{fqn} has no type symbol"),
            }
        }
    }

    /// A database holding the Java file `text` with the release 17 JDK on
    /// its classpath, or `None` on a machine without a JDK.
    fn with_jdk(text: &str) -> Option<(TestDb, SourceFile)> {
        let image = vlie_stubs::detect_jdk().path()?.to_path_buf();
        let ct_sym = vlie_stubs::jdk_release_view(&image, 17)?;
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        let entry = vlie_salsa::JarEntry::at_release(ct_sym, [7u8; 16], 17);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        Some((db, file))
    }

    /// REQ-1332: an annotation's name goes to the annotation type, each
    /// segment of a qualified one to its type, a class literal among its
    /// arguments to its class, and an element's name to the element.
    #[test]
    fn annotation_names_go_to_their_declarations() {
        let ann = "package p;\npublic @interface Ann {\n  int value() default 0;\n  \
                   Class<?> using() default Object.class;\n  \
                   @interface Inner { int value(); }\n}";
        let user = "package q;\nimport p.Ann;\nclass Codec {}\n\
                    @Ann(using = Codec.class)\nclass U {\n  \
                    @p.Ann.Inner(value = 2) int field;\n  @Ann(3) void f() {}\n}";
        let mut db = TestDb::new();
        let ann_id = db
            .add_file_at("p/Ann.java", ann, vlie_salsa::Language::Java)
            .1;
        let user_file = db
            .add_file_at("q/U.java", user, vlie_salsa::Language::Java)
            .0;
        let user_id = user_file.file_id(db.db());
        db.seal_workspace();
        for (use_at, declared) in [
            (at(user, "Ann(using", 0), (ann_id, at(ann, "Ann", 0))),
            (at(user, "using", 0), (ann_id, at(ann, "using", 0))),
            (at(user, "Codec.class", 0), (user_id, at(user, "Codec", 0))),
            (at(user, "Ann.Inner", 0), (ann_id, at(ann, "Ann", 0))),
            (at(user, "Inner", 0), (ann_id, at(ann, "Inner", 0))),
            (at(user, "value", 0), (ann_id, at(ann, "value", 1))),
            (at(user, "Ann(3)", 0), (ann_id, at(ann, "Ann", 0))),
        ] {
            match &definition(db.db(), user_file, use_at)[..] {
                [Destination::Workspace(t)] => {
                    assert_eq!((t.file, t.focus_range.start()), declared, "{use_at:?}");
                }
                other => panic!("{use_at:?}: {other:?}"),
            }
        }
    }

    /// REQ-1332: a Kotlin annotation's name goes to its type, through a
    /// package, an import alias, a use-site target and a group too.
    #[test]
    fn kotlin_annotation_names_go_to_their_types() {
        let ann = "package p\nannotation class Ann(val n: Int = 0) { annotation class Inner }";
        let user = "@file:p.Ann\npackage q\nimport p.Ann\nimport p.Ann as Other\n\
                    @Ann(1) class U(@param:Ann val a: Int) {\n  @p.Ann.Inner fun f() {}\n  \
                    @[Ann Other(2)] val b = 1\n}\n@Ann fun g() {}";
        let mut db = TestDb::new();
        let kotlin = vlie_salsa::Language::Kotlin;
        let ann_id = db.add_file_at("p/Ann.kt", ann, kotlin).1;
        let user_file = db.add_file_at("q/U.kt", user, kotlin).0;
        db.seal_workspace();
        let outer = at(ann, "Ann", 0);
        for (use_at, declared) in [
            (at(user, "Ann\npackage", 0), outer),
            (at(user, "Ann(1)", 0), outer),
            (at(user, "Ann val", 0), outer),
            (at(user, "Ann.Inner", 0), outer),
            (at(user, "Inner", 0), at(ann, "Inner", 0)),
            (at(user, "Ann Other", 0), outer),
            (at(user, "Other(2)", 0), outer),
            (at(user, "Ann fun", 0), outer),
        ] {
            match &definition(db.db(), user_file, use_at)[..] {
                [Destination::Workspace(t)] => {
                    assert_eq!(
                        (t.file, t.focus_range.start()),
                        (ann_id, declared),
                        "{use_at:?}"
                    );
                }
                other => panic!("{use_at:?}: {other:?}"),
            }
        }
    }

    /// REQ-1332, REQ-6891: a name in an annotation's value has a definition,
    /// wherever the annotation is: on a member, a parameter or a local, in a
    /// local class and on an expression.
    #[test]
    fn names_in_annotation_values_have_a_definition() {
        let java = "@interface A { int value(); }\nclass C {\n  static final int N = 1;\n  \
                    @A(N) void f() {\n    final int m = 2;\n    @A(m) int a = 0;\n    \
                    class L { @A(N) int g; @A(m) void h(@A(N) int p) {} }\n  }\n}";
        let kotlin = "annotation class A(val v: Int)\nconst val N = 1\n\
                      @A(N) class C<@A(N) T>(@A(N) val p: Int) {\n  \
                      @A(N) val q: Int\n    @A(N) get() = 1\n  \
                      @A(v = N) fun f(@A(N) x: Int) {\n    @A(N) val l = 1\n    \
                      class L { @A(N) fun h() {}\n @A(N) val i = 1 }\n    @A(N) l\n  }\n}\n\
                      @A(N) typealias T = Int\n";
        for (text, (db, file), name) in [
            (java, TestDb::single_java(java), "N"),
            (java, TestDb::single_java(java), "m"),
            (kotlin, TestDb::single_kotlin(kotlin), "N"),
        ] {
            let declared = at(text, &format!("{name} = "), 0);
            let close = format!("{name})");
            let uses: Vec<TextSize> = text
                .match_indices(&close)
                .map(|(i, _)| TextSize::from(i as u32))
                .collect();
            assert!(uses.len() >= 2);
            for use_at in uses {
                match &definition(db.db(), file, use_at)[..] {
                    [Destination::Workspace(t)] => {
                        assert_eq!(t.focus_range.start(), declared, "{name} at {use_at:?}");
                    }
                    other => panic!("{name} at {use_at:?}: {other:?}"),
                }
            }
        }
    }

    /// REQ-1332: a JDK annotation and its element names have a definition.
    /// Skipped on a machine without a JDK.
    #[test]
    fn jdk_annotation_names_have_a_definition() {
        let text = "class A {\n  @Override public String toString() { return \"\"; }\n  \
                    @SuppressWarnings(value = \"x\") void f() {}\n}";
        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        for (use_at, fqn) in [
            (at(text, "Override", 0), "java.lang.Override"),
            (
                at(text, "SuppressWarnings", 0),
                "java.lang.SuppressWarnings",
            ),
        ] {
            match symbol_at(db.db(), file, use_at) {
                Some(DefKind::Type(tid)) => assert_eq!(tid.fqn(db.db()).display(), fqn),
                _ => panic!("{fqn} has no type symbol"),
            }
        }
        match symbol_at(db.db(), file, at(text, "value", 0)) {
            Some(DefKind::Function(member)) => {
                assert_eq!(
                    member.owner.fqn(db.db()).display(),
                    "java.lang.SuppressWarnings"
                );
                assert_eq!(
                    def_name(db.db(), view_of(db.db(), file), &DefKind::Function(member))
                        .as_deref(),
                    Some("value")
                );
            }
            _ => panic!("the element `value` has no method symbol"),
        }
    }

    /// A file whose annotations give element values that name a class
    /// literal, a qualified constant and enum constants, on a class, a
    /// field, a method, a parameter and an element's default.
    pub(crate) const ELEMENT_VALUES: &str = "package q;\n\
        @interface A { Class<?> x() default Object.class; int y() default 0; E z() default E.V; }\n\
        enum E { V, W }\n\
        class Outer { static class Inner { static final int K = 1; } }\n\
        class C {}\n\
        @A(z = E.W)\n\
        class U {\n  @A(x = C.class) int f;\n  \
        @A(y = Outer.Inner.K) void m(@A(y = Outer.Inner.K) int p) {}\n}";

    /// REQ-1334, ADR-0766: every name in an annotation's element values
    /// goes to its declaration, as the same name in a method body does.
    #[test]
    fn names_in_element_values_go_to_their_declarations() {
        let text = ELEMENT_VALUES;
        let mut db = TestDb::new();
        let file = db
            .add_file_at("q/U.java", text, vlie_salsa::Language::Java)
            .0;
        db.seal_workspace();
        for (use_at, declared_at) in [
            (at(text, "C.class", 0), at(text, "C {}", 0)),
            (at(text, "Outer.Inner", 0), at(text, "Outer {", 0)),
            (at(text, "Inner.K", 0), at(text, "Inner {", 0)),
            (at(text, "K)", 0), at(text, "K = 1", 0)),
            (at(text, "Outer.Inner", 1), at(text, "Outer {", 0)),
            (at(text, "Inner.K", 1), at(text, "Inner {", 0)),
            (at(text, "K)", 1), at(text, "K = 1", 0)),
            (at(text, "E.W", 0), at(text, "E { V", 0)),
            (at(text, "W)", 0), at(text, "W }", 0)),
            (at(text, "E.V", 0), at(text, "E { V", 0)),
            (at(text, "V; }", 0), at(text, "V, W", 0)),
        ] {
            let targets = definition(db.db(), file, use_at);
            assert_eq!(targets.len(), 1, "{use_at:?}: {targets:?}");
            assert_eq!(focus_start(&targets), declared_at, "{use_at:?}");
        }
    }

    /// ADR-0766: a type's own annotations resolve in the scope around the
    /// type and its members' in the type, as javac reads them: `In`'s
    /// annotation gives `S.K`, 2, and its field's `In.K`, 3.
    #[test]
    fn element_values_resolve_in_their_declarations_scope() {
        let text = "@interface A { int y() default 0; }\n\
                    class S { static final int K = 2;\n  \
                    @A(y = K) static class In { static final int K = 3; @A(y = K) int f; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for (use_at, declared_at) in [
            (at(text, "K)", 0), at(text, "K = 2", 0)),
            (at(text, "K)", 1), at(text, "K = 3", 0)),
        ] {
            let targets = definition(db.db(), file, use_at);
            assert_eq!(targets.len(), 1, "{use_at:?}: {targets:?}");
            assert_eq!(focus_start(&targets), declared_at, "{use_at:?}");
        }
    }

    /// REQ-1334: a library type and constant named in an element value
    /// resolve and are references of the file. Skipped on a machine
    /// without a JDK.
    #[test]
    fn library_names_in_element_values_resolve() {
        let text = "import java.util.Map;\n\
                    @interface L { Thread.State s(); Class<?> c(); }\n\
                    class A { @L(s = Thread.State.NEW, c = Map.class) int f; }";
        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        let references = crate::references::file_references(db.db(), file);
        for (use_at, fqn) in [
            (at(text, "Thread.State.NEW", 0), "java.lang.Thread"),
            (at(text, "State.NEW", 0), "java.lang.Thread.State"),
            (at(text, "Map.class", 0), "java.util.Map"),
        ] {
            let symbol = symbol_at(db.db(), file, use_at);
            match &symbol {
                Some(DefKind::Type(tid)) => assert_eq!(tid.fqn(db.db()).display(), fqn),
                _ => panic!("{fqn} has no type symbol"),
            }
            assert!(
                references
                    .of(symbol.as_ref().unwrap())
                    .iter()
                    .any(|(range, _)| range.start() == use_at),
                "{fqn} is no reference"
            );
        }
        let constant = symbol_at(db.db(), file, at(text, "NEW", 0));
        match &constant {
            Some(kind @ DefKind::Field(_)) => {
                assert_eq!(
                    def_name(db.db(), view_of(db.db(), file), kind).as_deref(),
                    Some("NEW")
                );
            }
            _ => panic!("`NEW` has no field symbol"),
        }
        assert!(
            references
                .of(constant.as_ref().unwrap())
                .iter()
                .any(|(range, _)| range.start() == at(text, "NEW", 0))
        );
    }

    #[test]
    fn a_declaration_name_is_its_own_definition() {
        let text = "class A { void run() {} }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "run", 0));
        assert_eq!(target_text(text, &targets), ["run"]);
    }

    #[test]
    fn a_later_java_declarator_is_its_own_destination() {
        let text = "class A {\n int first, second[], third;\n int f() { return first + second[0] + third; }\n}\n";
        let (db, file) = TestDb::single_java(text);
        for name in ["first", "second", "third"] {
            let targets = definition(db.db(), file, at(text, name, 1));
            let [Destination::Workspace(target)] = targets.as_slice() else {
                panic!("{name}: {targets:?}");
            };
            let declared = text.find(name).unwrap();
            assert_eq!(usize::from(target.focus_range.start()), declared, "{name}");
        }
    }

    #[test]
    fn definition_deduplicates_duplicate_destinations() {
        // Compound assignment on a Kotlin property resolves read+write access
        // to the same property declaration; `definition` must return it once.
        let kt = "class Counter { var value: Int = 0 }\nfun bump(c: Counter) { c.value += 1 }\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(kt).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(kt, "value += 1", 0));
        assert_eq!(targets.len(), 1, "{targets:?}");
    }
}

#[cfg(test)]
mod alias_editor_tests {
    use super::*;

    #[test]
    fn alias_uses_keep_the_expanded_class_editor_requests() {
        let text = "package q\nopen class Row\nclass Sub : Row()\ntypealias Rows = Row\nval r: Rows? = null\n";
        let mut fixture = vlie_salsa::TestDb::new();
        let (file, _) = fixture.add_kotlin(text);
        fixture.seal_workspace();
        let db = fixture.db();
        let offset = TextSize::from(text.rfind("Rows").unwrap() as u32);
        let tid = crate::hierarchy::type_at(db, file, offset).unwrap();
        assert_eq!(tid.fqn(db).display(), "q.Row");
        let implementations = crate::implementation::implementation(db, file, offset);
        assert!(implementations.iter().any(|target| &text
            [usize::from(target.focus_range.start())..usize::from(target.focus_range.end())]
            == "Sub"));
        assert_eq!(
            crate::moniker::moniker(db, file, offset)
                .unwrap()
                .identifier,
            "q/Row"
        );
    }
}
