// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Member gathering for member completion (REQ-8773): the declared and
//! inherited members of a receiver's class that the cursor can reach.

mod signature;

use std::cell::{LazyCell, OnceCell};
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_types::MemberDeclKind;
use vlie_item_tree::{MemberItem, Modifiers, Name, TypeRef, Visibility};
use vlie_hir_queries::{DefKind, MemberId};
use vlie_name_resolution::FileImportMap;
use vlie_salsa::{Db, SourceFile, TypeId, WellKnownType};

use crate::access::{Access, is_body_class};
use crate::implementation::member_supertypes;
use crate::navigation::{def_target, type_decl};
use crate::render::{parameters, type_ref_text};
use crate::symbol::SymbolId;

use self::signature::{Signature, WrittenParam};
use super::expected::{score_declared, score_member};
use super::items::parameter_texts;
use super::{CompletionItem, CompletionKind, member_item, method_snippet};

/// Where member completion reads the members of one receiver: the
/// completing file and the receiver's class, every member being read as a
/// member of it.
struct Site<'db> {
    db: &'db dyn Db,
    file: SourceFile,
    receiver: TypeId<'db>,
    kotlin: bool,
    imports: OnceCell<Arc<FileImportMap<'db>>>,
}

impl<'db> Site<'db> {
    /// The signature of the method at `index` of `declarer`, a member of
    /// the receiver's class.
    fn signature(&self, declarer: TypeId<'db>, index: u32) -> Signature<'db> {
        let imports = self
            .imports
            .get_or_init(|| vlie_name_resolution::file_import_map(self.db, self.file));
        let resolved =
            vlie_inference_bodies::member_parameters(self.db, imports, self.receiver, declarer, index)
                .map(|read| read.types);
        let (params, mut variables): (Vec<TypeRef>, Vec<Name>) = if is_body_class(self.db, declarer)
        {
            match vlie_hir_queries::local_or_anon_members(self.db, declarer)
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
        if !is_body_class(self.db, declarer) {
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
pub(super) fn members<'db>(
    request: &super::Site<'db>,
    owner: TypeId<'db>,
    statics: Option<bool>,
) -> Vec<CompletionItem> {
    let access = &request.access;
    let (db, file, view) = (access.db, access.file, access.view);
    let kotlin = file.language(db) != Language::Java;
    let site = Site {
        db,
        file,
        receiver: owner,
        kotlin,
        imports: OnceCell::new(),
    };
    let mut out = Vec::new();
    let singleton = kotlin
        && matches!(
            type_decl(db, view, owner).kind(db),
            vlie_declaration_types::DeclKind::Object | vlie_declaration_types::DeclKind::CompanionObject
        );
    let mut taken = Taken::default();
    for (depth, tid) in std::iter::once(owner)
        .chain(member_supertypes(db, view, owner))
        .enumerate()
    {
        let base = if depth == 0 { 40 } else { 35 };
        // One lookup of the declaration answers for all its private members.
        let private = LazyCell::new(|| access.reaches_private(tid));
        let reaches = |visibility| visibility != Visibility::Private || *private;
        if is_body_class(db, tid) {
            let Some(items) = vlie_hir_queries::local_or_anon_members(db, tid) else {
                continue;
            };
            for (index, item) in (0u32..).zip(items.iter()) {
                let Some((mut completed, visibility)) =
                    local_or_anon_member_item(access, tid, index, item, statics, kotlin)
                else {
                    continue;
                };
                let new = reaches(visibility)
                    && if completed.kind == CompletionKind::Method {
                        taken.insert_method(&site, &completed.label, tid, index)
                    } else {
                        taken.insert_value(&completed.label)
                    };
                if new {
                    completed.score += base;
                    score_declared(request, &mut completed, MemberId::new(tid, index), item);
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
                || !reaches(member.visibility)
                || (member.visibility != Visibility::Private && !access.member(owner, tid, member))
            {
                continue;
            }
            let is_static = member.modifiers.contains(Modifiers::STATIC)
                || matches!(member.kind, MemberDeclKind::EnumConstant);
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
            score_member(request, &mut item, id);
            if object {
                item.score -= 30;
            }
            out.push(item);
        }
    }
    out
}

/// Completion item and declared visibility of one member of a local or
/// anonymous class (`vlie_hir_queries::local_or_anon_members`), which `vlie-declaration-index`'s
/// `type_decl` cannot index directly because `vlie-declaration-index` sits below
/// `vlie-hir-queries`.
fn local_or_anon_member_item<'db>(
    access: &Access<'db>,
    owner: TypeId<'db>,
    index: u32,
    member: &MemberItem,
    statics: Option<bool>,
    kotlin: bool,
) -> Option<(CompletionItem, Visibility)> {
    let db = access.db;
    let id = MemberId::new(owner, index);
    let (label, kind, detail, snippet, deprecated, is_static, symbol, visibility) = match member {
        MemberItem::Method(f) => {
            let params: Vec<(Option<String>, TypeRef)> = f
                .params
                .iter()
                .map(|p| (Some(p.name.as_str().to_owned()), p.type_ref.clone()))
                .collect();
            let shown = parameter_texts(db, access.view, id, &params, kotlin);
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
    if statics.is_some_and(|want_static| want_static != is_static) {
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
    use rowan::TextSize;
    use vlie_core::Language;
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

    /// REQ-8773: the name of a class a Kotlin body declares is no value, so
    /// it offers no instance member, as the name of any other class.
    #[test]
    fn a_kotlin_local_class_name_offers_no_instance_member() {
        let text = "fun f() {\n    class L { fun own() {} }\n    L.\n}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "L."));
        let names = labels(&found);
        assert!(!names.contains(&"own"), "{names:?}");
    }

    /// REQ-8773: a parameter that takes any number of arguments is shown as
    /// the language declares it, for a method of a class in a body too.
    #[test]
    fn a_variadic_parameter_is_shown_as_it_is_declared() {
        for (language, text, detail) in [
            (
                Language::Java,
                "class A { void f() { class L { void v(int a, int... b) {} } new L().",
                "(int a, int... b)",
            ),
            (
                Language::Kotlin,
                "fun f() {\n    class L { fun v(a: Int, vararg b: Int) {} }\n    L().",
                "(a: Int, vararg b: Int)",
            ),
            (
                Language::Kotlin,
                "fun Int.v(a: Int, vararg b: Int) {}\nfun f() {\n    1.",
                "(a: Int, vararg b: Int)",
            ),
        ] {
            let mut db = TestDb::new();
            let file = db.add_file_lang(&format!("{text}\n}} }}\n"), language).0;
            db.seal_workspace();
            let found = completion(db.db(), file, TextSize::of(text));
            let item = found.items.iter().find(|item| item.label == "v");
            let shown = item.and_then(|item| item.detail.as_deref());
            assert_eq!(shown, Some(detail), "{text}");
        }
    }
}
