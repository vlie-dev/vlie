// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Code lenses (SPC-0268, ADR-0447): a references count above each type,
//! method, constructor, field and Kotlin property, and an implementations
//! count above each declaration another one can implement, in Java and
//! Kotlin.
//!
//! Listing reads the file's outline and the declarations' kinds and
//! modifiers; only a declaration that may be overridden but needn't be
//! costs a search there, to learn whether anything overrides it.
//! [`lens_targets`] runs find references or find implementations when the
//! editor resolves a lens.

use rowan::TextRange;
use vlie_def::{DeclKind, Modifiers};
use vlie_hir::DefKind;
use vlie_salsa::{Db, Language, SourceFile};

use crate::structure::SymbolKind;
use crate::symbol::SymbolId;

/// What a lens counts.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LensKind {
    /// The declaration's references (REQ-9837).
    References,
    /// The declarations that implement or override it (REQ-9838).
    Implementations,
}

/// One lens: what it counts, for which declaration, above which name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lens {
    /// The declaration's name.
    pub range: TextRange,
    /// What it counts.
    pub kind: LensKind,
    /// The declaration.
    pub symbol: SymbolId,
}

/// The lenses of `file`, in offset order.
pub fn code_lenses(db: &dyn Db, file: SourceFile) -> Vec<Lens> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let kotlin = file.language(db) != Language::Java;
    let mut lenses = Vec::new();
    // The outline, not the workspace symbols, which leave constructors out.
    let mut outline =
        crate::structure::document_symbols(db, &crate::document::SyntaxDocument::File(file));
    let mut declarations = Vec::new();
    while let Some(symbol) = outline.pop() {
        outline.extend(symbol.children.iter().cloned());
        declarations.push(symbol);
    }
    for declared in &declarations {
        if !matches!(
            declared.kind,
            SymbolKind::Class
                | SymbolKind::Interface
                | SymbolKind::Enum
                | SymbolKind::Record
                | SymbolKind::Annotation
                | SymbolKind::Object
                | SymbolKind::Method
                | SymbolKind::Function
                | SymbolKind::Constructor
                | SymbolKind::Field
                | SymbolKind::Property
        ) {
            continue;
        }
        let at = declared.selection_range.start();
        let Some(symbol) = crate::navigation::symbol_at(db, file, at) else {
            continue;
        };
        let Some(id) = SymbolId::of_in(db, crate::navigation::symbol_view(db, file), &symbol)
        else {
            continue;
        };
        lenses.push(Lens {
            range: declared.selection_range,
            kind: LensKind::References,
            symbol: id.clone(),
        });
        let shown = match implementable(db, &symbol, kotlin) {
            Implementable::No => false,
            Implementable::Always => true,
            Implementable::IfImplemented => crate::implementation::is_implemented(
                db,
                crate::navigation::symbol_view(db, file),
                &symbol,
            ),
        };
        if shown {
            lenses.push(Lens {
                range: declared.selection_range,
                kind: LensKind::Implementations,
                symbol: id,
            });
        }
    }
    lenses.sort_by_key(|lens| lens.range.start());
    lenses
}

/// Reference lenses over the declarations in a read-only library document.
/// The identity retains the archive view, and its usage key spans copies.
pub fn library_code_lenses(db: &dyn Db, document: &crate::library::LibraryDocument) -> Vec<Lens> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let Some(view) = crate::library::document_view(db, document) else {
        return Vec::new();
    };
    let mut lenses: Vec<_> = crate::library::declaration_symbols(db, document)
        .into_iter()
        .filter_map(|(symbol, range)| {
            Some(Lens {
                range,
                kind: LensKind::References,
                symbol: SymbolId::of_in(db, view, &symbol)?,
            })
        })
        .collect();
    lenses.sort_by_key(|lens| lens.range.start());
    lenses.dedup();
    lenses
}

/// What a lens's count counts, as the places its command opens: the
/// references of `symbol`, its declaration left out, or its
/// implementations.
pub fn lens_targets(
    db: &dyn Db,
    symbol: &SymbolId,
    kind: LensKind,
) -> Vec<(vlie_common::FileId, TextRange)> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullSemantic {
        return Vec::new();
    }
    let Some(view) = symbol.view(db) else {
        return Vec::new();
    };
    let Some(resolved) = symbol.resolve(db) else {
        return Vec::new();
    };
    match kind {
        LensKind::References => crate::references::find_references_in(db, view, &resolved, false)
            .into_iter()
            .map(|reference| (reference.file, reference.range))
            .collect(),
        LensKind::Implementations => crate::implementation::implementations(db, view, &resolved)
            .into_iter()
            .map(|target| (target.file, target.focus_range))
            .collect(),
    }
}

/// Whether a declaration gets an implementations lens.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Implementable {
    /// Nothing can override it.
    No,
    /// It must be implemented, so a count of zero tells the reader
    /// something: an interface, an abstract or Kotlin `sealed` class, an
    /// abstract method and an interface's instance method.
    Always,
    /// It may be overridden: a Java class or method that isn't `final`, a
    /// Kotlin `open` one, and a Kotlin `override` that isn't `final`. Its
    /// lens shows only when something overrides it, because nearly every
    /// Java declaration may be overridden, and a zero above each would bury
    /// the counts that matter.
    IfImplemented,
}

/// Whether another declaration can implement or override `symbol`, from a
/// file in Kotlin when `kotlin`, whose declarations are final by default.
fn implementable(db: &dyn Db, symbol: &DefKind<'_>, kotlin: bool) -> Implementable {
    let overridable = |modifiers: Modifiers| {
        if kotlin {
            modifiers.contains(Modifiers::OPEN)
                || (modifiers.contains(Modifiers::OVERRIDE)
                    && !modifiers.contains(Modifiers::FINAL))
        } else {
            !modifiers.contains(Modifiers::FINAL)
        }
    };
    match symbol {
        DefKind::Type(tid) => {
            let decl = vlie_def::type_decl(db, *tid);
            let modifiers = decl.modifiers(db);
            match decl.kind(db) {
                DeclKind::Interface | DeclKind::FunInterface => Implementable::Always,
                DeclKind::Class
                    if modifiers.contains(Modifiers::ABSTRACT)
                        || modifiers.contains(Modifiers::SEALED) =>
                {
                    Implementable::Always
                }
                DeclKind::Class if overridable(modifiers) => Implementable::IfImplemented,
                _ => Implementable::No,
            }
        }
        // A Kotlin property overrides as a method does.
        DefKind::Function(member) | DefKind::Property(member) => {
            let owner = vlie_def::type_decl(db, member.owner);
            let Some(decl) = owner.member(db, member.index) else {
                return Implementable::No;
            };
            let modifiers = decl.modifiers;
            if modifiers.contains(Modifiers::STATIC)
                || decl.visibility == vlie_def::Visibility::Private
            {
                return Implementable::No;
            }
            let in_interface =
                matches!(owner.kind(db), DeclKind::Interface | DeclKind::FunInterface);
            if modifiers.contains(Modifiers::ABSTRACT) || in_interface {
                return Implementable::Always;
            }
            // A final class's methods can't be overridden, whatever they say.
            let owner_extendable = match owner.kind(db) {
                DeclKind::Class => {
                    let owner_modifiers = owner.modifiers(db);
                    owner_modifiers.contains(Modifiers::ABSTRACT)
                        || owner_modifiers.contains(Modifiers::SEALED)
                        || overridable(owner_modifiers)
                }
                _ => false,
            };
            if owner_extendable && overridable(modifiers) {
                Implementable::IfImplemented
            } else {
                Implementable::No
            }
        }
        _ => Implementable::No,
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    fn lenses_of(db: &TestDb, file: SourceFile) -> Vec<(String, LensKind)> {
        let text = file.content(db.db());
        code_lenses(db.db(), file)
            .into_iter()
            .map(|lens| {
                (
                    text[std::ops::Range::<usize>::from(lens.range)].to_owned(),
                    lens.kind,
                )
            })
            .collect()
    }

    /// REQ-9837, REQ-9838: every declaration gets a references lens, and an
    /// interface and its method an implementations lens, in Java.
    #[test]
    fn java_declarations_get_their_lenses() {
        let text = "interface Shape { double area(); }\nclass Square implements Shape {\n  int side;\n  public double area() { return side * side; }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        use LensKind::{Implementations as I, References as R};
        assert_eq!(
            lenses_of(&db, file),
            [
                ("Shape".to_owned(), R),
                ("Shape".to_owned(), I),
                ("area".to_owned(), R),
                ("area".to_owned(), I),
                ("Square".to_owned(), R),
                ("side".to_owned(), R),
                ("area".to_owned(), R),
            ]
        );
        let shape = code_lenses(db.db(), file).swap_remove(1);
        let found = lens_targets(db.db(), &shape.symbol, shape.kind);
        assert_eq!(found.len(), 1, "Square implements Shape: {found:?}");
    }

    /// The names that carry an implementations lens in `text`.
    fn implementable_names(db: &TestDb, file: SourceFile) -> Vec<String> {
        lenses_of(db, file)
            .into_iter()
            .filter(|(_, kind)| *kind == LensKind::Implementations)
            .map(|(name, _)| name)
            .collect()
    }

    /// BUG-0922: a constructor, a record and a record's component each get
    /// a references lens (REQ-9837).
    #[test]
    fn constructors_records_and_components_get_lenses() {
        let text = "final class Box {\n  Box() {}\n}\nrecord Pt(int x) {}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let named: Vec<String> = lenses_of(&db, file)
            .into_iter()
            .filter(|(_, kind)| *kind == LensKind::References)
            .map(|(name, _)| name)
            .collect();
        assert_eq!(named, ["Box", "Box", "Pt", "x"]);
    }

    /// REQ-9939: a Java class or method that isn't `final` gets an
    /// implementations lens when something overrides it, and none when
    /// nothing does or it can't be overridden.
    #[test]
    fn java_overridden_declarations_get_implementations_lenses() {
        let text = "class Base {\n  void run() {}\n  void stay() {}\n  final void fixed() {}\n}\nclass Sub extends Base {\n  void run() {}\n}\nfinal class Done {\n  void run() {}\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        assert_eq!(implementable_names(&db, file), ["Base", "run"]);
    }

    /// #797: a Java getter overrides the Kotlin property whose name it
    /// projects to, and a Java setter a `var`'s, so an open property a Java
    /// subclass overrides that way gets an implementations lens that finds
    /// them; a private getter overrides nothing.
    #[test]
    fn a_java_accessor_implements_a_kotlin_property() {
        let kotlin = "package p\n\nopen class Base {\n    open val name: String = \"b\"\n    open var size: Int = 0\n    open val hidden: Int = 0\n}\n";
        let java = "package p;\n\nclass Sub extends Base {\n    @Override public String getName() { return \"s\"; }\n    @Override public void setSize(int size) {}\n    private int getHidden() { return 1; }\n}\n";
        let mut db = TestDb::new();
        let file = db
            .add_file_at("src/p/Base.kt", kotlin, vlie_salsa::Language::Kotlin)
            .0;
        db.add_file_at("src/p/Sub.java", java, vlie_salsa::Language::Java);
        db.seal_workspace();
        let lens_of = |property: &str| {
            code_lenses(db.db(), file).into_iter().find(|lens| {
                lens.kind == LensKind::Implementations
                    && &kotlin[std::ops::Range::<usize>::from(lens.range)] == property
            })
        };
        for property in ["name", "size"] {
            let lens = lens_of(property)
                .unwrap_or_else(|| panic!("{property}: {:?}", lenses_of(&db, file)));
            assert_eq!(
                lens_targets(db.db(), &lens.symbol, lens.kind).len(),
                1,
                "{property}"
            );
        }
        assert!(lens_of("hidden").is_none(), "{:?}", lenses_of(&db, file));
    }

    /// REQ-9939, #797: a Kotlin property overrides as a method does, so an
    /// abstract one gets an implementations lens and its override is found,
    /// an open one nobody overrides gets none, and a top-level function gets
    /// a references lens.
    #[test]
    fn kotlin_properties_and_top_level_functions_get_their_lenses() {
        let text = "abstract class Shape {\n    abstract val sides: Int\n}\nclass Square : Shape() {\n    override val sides = 4\n}\nopen class Base {\n    open val n = 1\n}\nfun top() = 1\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        assert_eq!(implementable_names(&db, file), ["Shape", "sides"]);
        let sides = code_lenses(db.db(), file)
            .into_iter()
            .find(|lens| {
                lens.kind == LensKind::Implementations
                    && &text[std::ops::Range::<usize>::from(lens.range)] == "sides"
            })
            .unwrap();
        let found = lens_targets(db.db(), &sides.symbol, sides.kind);
        assert_eq!(found.len(), 1, "Square overrides sides: {found:?}");
        let referenced: Vec<String> = lenses_of(&db, file)
            .into_iter()
            .filter(|(_, kind)| *kind == LensKind::References)
            .map(|(name, _)| name)
            .collect();
        assert!(referenced.contains(&"top".to_owned()), "{referenced:?}");
    }

    /// REQ-9837, REQ-9939: in Kotlin, an abstract class and member always
    /// get an implementations lens, an `open` one when something overrides
    /// it, and a final one never.
    #[test]
    fn kotlin_overridable_declarations_get_implementations_lenses() {
        let text = "abstract class Shape {\n    abstract fun area(): Int\n}\nopen class Base {\n    open fun run() {}\n    open fun idle() {}\n    fun stay() {}\n    val name = \"b\"\n}\nclass Sub : Base() {\n    override fun run() {}\n}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        assert_eq!(
            implementable_names(&db, file),
            ["Shape", "area", "Base", "run"]
        );
        let references = lenses_of(&db, file)
            .into_iter()
            .filter(|(_, kind)| *kind == LensKind::References)
            .count();
        assert_eq!(
            references, 9,
            "Shape, area, Base, run, idle, stay, name, Sub, run"
        );
    }
}
