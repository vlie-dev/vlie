// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member gathering for member completion (REQ-8773): the declared and
//! inherited members of a receiver's class that the cursor can reach.

mod signature;

use std::cell::OnceCell;
use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::{MemberDeclKind, MemberItem, Modifiers, Name, TypeRef, Visibility};
use vlie_hir::{DefKind, MemberId};
use vlie_parser::SyntaxNode;
use vlie_resolve::FileImportMap;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId, WellKnownType};

use crate::implementation::member_supertypes;
use crate::navigation::{def_target, is_type_declaration, type_decl};
use crate::render::{param_text, parameters, type_ref_text};
use crate::symbol::SymbolId;

use self::signature::{Signature, WrittenParam};
use super::{CompletionItem, CompletionKind, member_item, method_snippet};

/// Where member completion reads the members of one receiver: the
/// completing file, the receiver's class every member is read as a member
/// of, and the cursor, whose position decides which private members it
/// reaches.
struct Site<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    receiver: TypeId<'db>,
    at: TextSize,
    kotlin: bool,
    root: SyntaxNode,
    imports: OnceCell<Arc<FileImportMap<'db>>>,
}

impl<'db> Site<'db> {
    /// The signature of the method at `index` of `declarer`, a member of
    /// the receiver's class.
    fn signature(&self, declarer: TypeId<'db>, index: u32) -> Signature<'db> {
        let imports = self
            .imports
            .get_or_init(|| vlie_resolve::file_import_map(self.db, self.file));
        let resolved =
            vlie_infer::member_parameters(self.db, imports, self.receiver, declarer, index)
                .map(|read| read.types);
        let (params, mut variables): (Vec<TypeRef>, Vec<Name>) =
            if is_local_or_anonymous(self.db, declarer) {
                match vlie_hir::local_or_anon_members(self.db, declarer)
                    .as_deref()
                    .and_then(|items| items.get(index as usize))
                {
                    Some(MemberItem::Method(f)) => (
                        f.params.iter().map(|p| p.type_ref.clone()).collect(),
                        f.type_params.iter().map(|p| p.name.clone()).collect(),
                    ),
                    _ => (Vec::new(), Vec::new()),
                }
            } else {
                let view = crate::navigation::view_of(self.db, self.file);
                let params = parameters(self.db, view, MemberId::new(declarer, index))
                    .into_iter()
                    .map(|(_, ty)| ty)
                    .collect();
                (params, Vec::new())
            };
        if !is_local_or_anonymous(self.db, declarer) {
            let view = crate::navigation::view_of(self.db, self.file);
            variables.extend(
                type_decl(self.db, view, declarer)
                    .type_params(self.db)
                    .iter()
                    .map(|p| p.name.clone()),
            );
        }
        Signature {
            resolved,
            written: params
                .iter()
                .map(|ty| WrittenParam::of(ty, &variables, self.kotlin))
                .collect(),
        }
    }

    /// Whether the cursor reaches a member of `declarer` with `visibility`.
    /// A private member is reachable in Java anywhere inside the top-level
    /// class that encloses its declaration (JLS 6.6.1), and in Kotlin inside
    /// the class that declares it, or the class a companion object belongs
    /// to; a local or anonymous class is such a class too (REQ-2527).
    fn reaches(&self, declarer: TypeId<'db>, visibility: Visibility) -> bool {
        if visibility != Visibility::Private {
            return true;
        }
        let Some(declaration) = self.declaration(declarer) else {
            return false;
        };
        let scope = if self.kotlin {
            if is_companion(&declaration) {
                declaration
                    .ancestors()
                    .skip(1)
                    .find(|n| is_type_declaration(n.kind()))
                    .unwrap_or(declaration)
            } else {
                declaration
            }
        } else {
            declaration
                .ancestors()
                .filter(|n| is_type_declaration(n.kind()))
                .last()
                .unwrap_or(declaration)
        };
        scope.text_range().contains_inclusive(self.at)
    }

    /// The declaration of `declarer` in the completing file: a type
    /// declaration, or the creation or object expression that declares an
    /// anonymous class. `None` for a type another file or a library
    /// declares, whose private members the cursor never reaches.
    fn declaration(&self, declarer: TypeId<'db>) -> Option<SyntaxNode> {
        let here = self.file.file_id(self.db);
        let range: TextRange = match declarer.origin(self.db) {
            DeclOrigin::Source(file) if vlie_salsa::same_declaring_file(self.db, file, here) => {
                let location = crate::navigation::def_location(self.db, &DefKind::Type(declarer))?;
                return vlie_salsa::same_declaring_file(self.db, location.file, here)
                    .then(|| {
                        crate::navigation::declaration_node(self.db, location.file, location.ast_id)
                    })
                    .flatten();
            }
            DeclOrigin::Local { file, .. } | DeclOrigin::Anonymous { file, .. }
                if vlie_salsa::same_declaring_file(self.db, file, here) =>
            {
                let (func, index) = vlie_hir::declaring_body(self.db, declarer)?;
                let body = vlie_hir::function_body(self.db, func);
                let site = match declarer.origin(self.db) {
                    DeclOrigin::Local { .. } => body
                        .body
                        .local_classes
                        .get(index as usize)
                        .map(|class| class.declaration_site.clone()),
                    _ => body
                        .body
                        .anonymous_classes
                        .get(index as usize)
                        .and_then(|class| class.declaration_site.clone()),
                }?;
                site.file_range(vlie_hir::body_base_offset(self.db, func))
            }
            _ => return None,
        };
        self.root
            .covering_element(range)
            .into_node()
            .filter(|node| node.text_range() == range)
    }
}

/// Whether `declaration` is a Kotlin companion object.
fn is_companion(declaration: &SyntaxNode) -> bool {
    declaration.kind() == SyntaxKind::KT_OBJECT_DECL
        && declaration
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .flat_map(|list| list.descendants_with_tokens())
            .any(|t| t.as_token().is_some_and(|t| t.text() == "companion"))
}

/// Whether `tid` is a local or anonymous class, whose members
/// `vlie_hir::local_or_anon_members` reads, since `type_decl` cannot.
fn is_local_or_anonymous(db: &dyn Db, tid: TypeId<'_>) -> bool {
    matches!(
        tid.origin(db),
        DeclOrigin::Local { .. } | DeclOrigin::Anonymous { .. }
    )
}

/// One method `members` has taken: where it is declared, and its
/// signature once a later method of the same name asks for it.
struct TakenMethod<'db> {
    declarer: TypeId<'db>,
    index: u32,
    signature: Option<Signature<'db>>,
}

/// The candidates `members` has taken, by what makes a member the same one
/// a subtype redeclares: a method by its name and signature, so that
/// `put(int)` and `put(long)` are two members and an override is one, and
/// any other member by its name. A method's signature is read only when a
/// second method of its name comes, since most names have one method.
#[derive(Default)]
struct Taken<'db> {
    values: FxHashSet<SmolStr>,
    methods: FxHashMap<SmolStr, Vec<TakenMethod<'db>>>,
}

impl<'db> Taken<'db> {
    /// Records the field, property or enum constant `label`, and says
    /// whether it is new.
    fn insert_value(&mut self, label: &SmolStr) -> bool {
        self.values.insert(label.clone())
    }

    /// Records the method `label` at `index` of `declarer`, and says
    /// whether it is new rather than an override of one already taken.
    fn insert_method(
        &mut self,
        site: &Site<'db>,
        label: &SmolStr,
        declarer: TypeId<'db>,
        index: u32,
    ) -> bool {
        let seen = self.methods.entry(label.clone()).or_default();
        let signature = if seen.is_empty() {
            None
        } else {
            let mine = site.signature(declarer, index);
            for earlier in seen.iter_mut() {
                let theirs = earlier
                    .signature
                    .get_or_insert_with(|| site.signature(earlier.declarer, earlier.index));
                if mine.redeclares(theirs, site.db) {
                    return false;
                }
            }
            Some(mine)
        };
        seen.push(TakenMethod {
            declarer,
            index,
            signature,
        });
        true
    }
}

/// The members of `owner` and its supertypes a receiver can reach from the
/// cursor at `at`: the static ones after a type, the instance ones after a
/// value, both for a method reference (`statics` is `None`).
pub(super) fn members(
    db: &dyn Db,
    file: SourceFile,
    owner: TypeId<'_>,
    statics: Option<bool>,
    kotlin: bool,
    at: TextSize,
) -> Vec<CompletionItem> {
    let view = crate::navigation::view_of(db, file);
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let access = crate::access::Access::at(db, file, &root, at);
    let expected = super::expected::expected_type(&access, &root, at);
    let site = Site {
        db,
        file,
        receiver: owner,
        at,
        kotlin,
        root,
        imports: OnceCell::new(),
    };
    let mut out = Vec::new();
    let singleton = kotlin
        && matches!(
            type_decl(db, view, owner).kind(db),
            vlie_def::DeclKind::Object | vlie_def::DeclKind::CompanionObject
        );
    let mut taken = Taken::default();
    for (depth, tid) in std::iter::once(owner)
        .chain(member_supertypes(db, view, owner))
        .enumerate()
    {
        let base = if depth == 0 { 40 } else { 35 };
        if is_local_or_anonymous(db, tid) {
            let Some(items) = vlie_hir::local_or_anon_members(db, tid) else {
                continue;
            };
            for (index, item) in (0u32..).zip(items.iter()) {
                let Some((mut completed, visibility)) =
                    local_or_anon_member_item(db, tid, index, item, statics, kotlin)
                else {
                    continue;
                };
                let new = site.reaches(tid, visibility)
                    && if completed.kind == CompletionKind::Method {
                        taken.insert_method(&site, &completed.label, tid, index)
                    } else {
                        taken.insert_value(&completed.label)
                    };
                if new {
                    completed.score += base;
                    out.push(completed);
                }
            }
            continue;
        }
        let object =
            tid.is(db, WellKnownType::JavaLangObject) || tid.is(db, WellKnownType::KotlinAny);
        let decl = type_decl(db, view, tid);
        for member in decl.members(db).iter() {
            if matches!(member.kind, MemberDeclKind::Constructor { .. })
                || !site.reaches(tid, member.visibility)
                || (member.visibility != Visibility::Private && !access.member(owner, tid, member))
            {
                continue;
            }
            let is_static = member.modifiers.contains(Modifiers::STATIC)
                || matches!(member.kind, MemberDeclKind::EnumConstant { .. });
            if let Some(want_static) = statics
                && (want_static && !singleton) != is_static
            {
                continue;
            }
            let id = MemberId::new(tid, member.member_index);
            let Some(mut item) = member_item(db, view, id, kotlin) else {
                continue;
            };
            let new = if item.kind == CompletionKind::Method {
                taken.insert_method(&site, &item.label, tid, member.member_index)
            } else {
                taken.insert_value(&item.label)
            };
            if !new {
                continue;
            }
            item.score += base;
            if let Some(expected) = expected {
                item.score += super::expected::member_match(&access, id, expected);
            }
            if object {
                item.score -= 30;
            }
            out.push(item);
        }
    }
    out
}

/// Completion item and declared visibility of one member of a local or
/// anonymous class (`vlie_hir::local_or_anon_members`), which `vlie-def`'s
/// `type_decl` cannot index directly because `vlie-def` sits below
/// `vlie-hir`.
fn local_or_anon_member_item<'db>(
    db: &'db dyn Db,
    owner: TypeId<'db>,
    index: u32,
    member: &MemberItem,
    statics: Option<bool>,
    kotlin: bool,
) -> Option<(CompletionItem, Visibility)> {
    let id = MemberId::new(owner, index);
    let (label, kind, detail, snippet, deprecated, is_static, symbol, visibility) = match member {
        MemberItem::Method(f) => {
            let params: Vec<(Option<String>, TypeRef)> = f
                .params
                .iter()
                .map(|p| (Some(p.name.as_str().to_owned()), p.type_ref.clone()))
                .collect();
            let shown: Vec<String> = params
                .iter()
                .map(|(name, ty)| param_text(name.as_deref(), ty, kotlin))
                .collect();
            let snippet = method_snippet(f.name.as_str(), &params, kotlin);
            let returns = f.return_type.as_ref().map(|t| type_ref_text(t, kotlin));
            let detail = match returns {
                Some(r) if kotlin => format!("({}): {r}", shown.join(", ")),
                Some(r) => format!("{r} ({})", shown.join(", ")),
                None => format!("({})", shown.join(", ")),
            };
            (
                SmolStr::new(f.name.as_str()),
                CompletionKind::Method,
                Some(detail),
                Some(snippet),
                f.annotations.iter().any(|a| a.simple_name_is("Deprecated")),
                f.modifiers.contains(Modifiers::STATIC),
                DefKind::Function(id),
                f.visibility,
            )
        }
        MemberItem::Field(f) => (
            SmolStr::new(f.name.as_str()),
            CompletionKind::Field,
            Some(type_ref_text(&f.type_ref, kotlin)),
            None,
            f.annotations.iter().any(|a| a.simple_name_is("Deprecated")),
            f.modifiers.contains(Modifiers::STATIC),
            DefKind::Field(id),
            f.visibility,
        ),
        MemberItem::Property(p) => (
            SmolStr::new(p.name.as_str()),
            CompletionKind::Property,
            p.type_ref.as_ref().map(|t| type_ref_text(t, kotlin)),
            None,
            p.annotations.iter().any(|a| a.simple_name_is("Deprecated")),
            p.modifiers.contains(Modifiers::STATIC),
            DefKind::Property(id),
            p.visibility,
        ),
        MemberItem::EnumConstant(c) => (
            SmolStr::new(c.name.as_str()),
            CompletionKind::EnumMember,
            None,
            None,
            c.annotations.iter().any(|a| a.simple_name_is("Deprecated")),
            true,
            DefKind::Field(id),
            Visibility::Public,
        ),
        MemberItem::Constructor(_)
        | MemberItem::Initializer(_)
        | MemberItem::Nested(_)
        | MemberItem::TypeAlias(_) => {
            return None;
        }
    };
    if let Some(want_static) = statics
        && !kotlin
        && want_static != is_static
    {
        return None;
    }
    Some((
        CompletionItem {
            label,
            kind,
            detail,
            snippet,
            import: None,
            insert: None,
            deprecated,
            target: def_target(db, &symbol),
            symbol: SymbolId::of(db, &symbol),
            remove: None,
            stub: None,
            score: 0,
        },
        visibility,
    ))
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::super::completion;
    use super::super::tests::{end_of, labels};

    /// REQ-8773 in Kotlin: `this.` inside an object expression offers the
    /// members the expression declares itself.
    #[test]
    fn a_kotlin_object_expression_offers_its_own_members() {
        let text = "\
class PoolEntry
fun make() {
    val o = object {
        val prop = 1
        fun own() {}
        fun f() {
            this.
        }
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "this."));
        let names = labels(&found);
        assert!(
            names.contains(&"own") && names.contains(&"prop") && names.contains(&"f"),
            "object this.: {names:?}"
        );
        assert!(!names.contains(&"PoolEntry"), "object this.: {names:?}");
    }

    /// REQ-2527 and REQ-8773: a private member of a Kotlin object expression
    /// is offered inside the expression only, so `o.` outside it leaves
    /// `hidden` out and `this.` inside it offers it.
    #[test]
    fn a_kotlin_object_expressions_private_member_stays_inside_it() {
        let text = "\
fun make() {
    val o = object {
        private fun hidden() {}
        fun shown() {}
        fun inside() {
            this.
        }
    }
    o.
}
";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();

        let inside = completion(db.db(), file, end_of(text, "this."));
        let names = labels(&inside);
        assert!(
            names.contains(&"hidden") && names.contains(&"shown"),
            "this.: {names:?}"
        );

        let outside = completion(db.db(), file, end_of(text, "o."));
        let names = labels(&outside);
        assert!(names.contains(&"shown"), "o.: {names:?}");
        assert!(!names.contains(&"hidden"), "o.: {names:?}");
    }

    /// REQ-2527 and REQ-8773: a private member of a Java anonymous class is
    /// offered anywhere in the top-level class around it (JLS 6.6.1), and a
    /// private member of a Kotlin nested class only inside that class, its
    /// companion's inside the class it belongs to too.
    #[test]
    fn a_private_member_is_offered_where_its_language_reaches_it() {
        let java = "\
class Top {
    void m() {
        new Object() { private int secret; void own() {} }.
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(java).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(java, "}."));
        let names = labels(&found);
        assert!(
            names.contains(&"secret") && names.contains(&"own"),
            "java anonymous: {names:?}"
        );

        let kotlin = "\
class Outer {
    class Nested { private val nestedSecret = 1; val nestedOpen = 2 }
    companion object Store { private val companionSecret = 3; val companionOpen = 4 }
    fun f(n: Nested) {
        n.
    }
    fun g(c: Store) {
        c.
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_kotlin(kotlin).0;
        db.seal_workspace();
        let nested = completion(db.db(), file, end_of(kotlin, "n."));
        let names = labels(&nested);
        assert!(names.contains(&"nestedOpen"), "nested: {names:?}");
        assert!(!names.contains(&"nestedSecret"), "nested: {names:?}");

        let companion = completion(db.db(), file, end_of(kotlin, "        c."));
        let names = labels(&companion);
        assert!(names.contains(&"companionSecret"), "companion: {names:?}");
    }

    /// `kotlin.Any` carries the same root-object penalty as `java.lang.Object`,
    /// so its methods rank below inherited superclass members and extensions
    /// even when `Any` comes from the modeled Kotlin builtins without a stdlib.
    #[test]
    fn kotlin_any_members_rank_below_inherited_members_and_extensions() {
        let text = "\
open class Base {
    fun zebra() {}
}
class Child : Base() {
    fun own() {}
}
fun Child.ext() {}
fun use(c: Child) {
    c.
}
";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "c."));
        let names = labels(&found);
        let pos = |name: &str| {
            names
                .iter()
                .position(|&l| l == name)
                .unwrap_or_else(|| panic!("{name} missing from {names:?}"))
        };
        assert!(pos("own") < pos("zebra"), "{names:?}");
        assert!(pos("zebra") < pos("ext"), "{names:?}");
        for any_member in ["equals", "hashCode", "toString"] {
            assert!(
                pos("ext") < pos(any_member),
                "{any_member} should rank after extensions: {names:?}"
            );
        }
    }
}
