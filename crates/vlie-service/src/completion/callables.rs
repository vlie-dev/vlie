// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The top-level Kotlin functions and properties completion offers: the
//! extensions that take the value before a `.`, `?.` or `::`, and the
//! declarations in scope that a `::` with no qualifier refers to.

use rowan::{TextRange, TextSize};
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::{SmolStr, format_smolstr};
use vlie_common::{Language, SyntaxKind};
use vlie_def::Item;
use vlie_hir::{DefKind, FunctionLoc, MemberId};
use vlie_infer::ExtensionKind;
use vlie_parser::positioning::significant_token_before;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_resolve::CompletionCandidateKind;
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_types::{Type, TypeKind};

use super::names::locals;
use super::receiver::{Value, member_classes};
use super::{CompletionItem, CompletionKind, Imports, Site, members, method_snippet, name_score};
use crate::callables::{CallableLookup, CallableTarget, KotlinCallable, kotlin_callables};
use crate::navigation::{def_target, file_package, type_decl};
use crate::render::{param_text, type_ref_text};
use crate::symbol::SymbolId;

/// The rank of a declaration the file already sees.
const IN_SCOPE: i32 = 30;

/// The rank of a library extension that needs an import, a type's that needs
/// one.
const UNIMPORTED: i32 = 5;

/// The rank of an extension the file sees or the project declares: below the
/// receiver's members, and a shorter name first. A receiver can have more
/// extensions than a list holds, and a base operation such as `map` is then
/// ahead of its longer variants, such as `mapIndexedNotNullTo`.
fn extension_score(name: &str) -> i32 {
    const LONGEST: usize = 20;
    IN_SCOPE - i32::try_from(name.len().min(LONGEST)).unwrap_or_default()
}

/// What the completing file sees without a further import.
struct Scope<'a> {
    typed: &'a str,
    lowered: String,
    package: SmolStr,
    implicit: &'static [&'static str],
    imports: Imports,
}

impl<'a> Scope<'a> {
    fn of(site: &Site<'_>, typed: &'a str) -> Self {
        let (db, file) = (site.access.db, site.access.file);
        Scope {
            typed,
            lowered: typed.to_lowercase(),
            package: file_package(db, file),
            implicit: vlie_salsa::target_platform_of(db, file.file_id(db)).kotlin_imports(),
            imports: Imports::of(db, file),
        }
    }

    fn matches(&self, name: &str) -> bool {
        name_score(name, self.typed, &self.lowered).is_some()
    }

    /// The name the file calls `found` by, and the import it needs for it.
    fn name(&self, found: &KotlinCallable<'_>) -> (SmolStr, Option<SmolStr>) {
        let fqn = qualified(&found.package, &found.name);
        if let Some(alias) = self.imports.alias(&fqn) {
            return (alias.clone(), None);
        }
        let seen = found.package == self.package
            || self.imports.names(&fqn)
            || self.implicit.contains(&found.package.as_str());
        (found.name.clone(), (!seen).then(|| quoted(&fqn)))
    }
}

pub(super) fn qualified(package: &str, name: &str) -> SmolStr {
    if package.is_empty() {
        name.into()
    } else {
        format_smolstr!("{package}.{name}")
    }
}

/// `fqn` as an import directive writes it, each name Kotlin reads only in
/// backticks in them.
pub(super) fn quoted(fqn: &str) -> SmolStr {
    let segments: Vec<String> = fqn
        .split('.')
        .map(|name| crate::rename::kotlin_quoted(name).unwrap_or_else(|| name.to_owned()))
        .collect();
    segments.join(".").into()
}

/// The top-level extensions that the value `receiver` can call and whose
/// name matches `typed`, with the import each one needs.
fn extensions(site: &Site<'_>, receiver: &Value<'_>, typed: &str) -> Vec<Extension> {
    let (db, file) = (site.access.db, site.access.file);
    let Some(func) = receiver.func else {
        return Vec::new();
    };
    let scope = Scope::of(site, typed);
    let found: Vec<_> = kotlin_callables(db, file, CallableLookup::Receiver(receiver.ty))
        .into_iter()
        .filter(|found| found.is_extension)
        .filter_map(|found| {
            let (name, import) = scope.name(&found);
            let target = match found.target {
                CallableTarget::Function(member) => (member, ExtensionKind::Function),
                CallableTarget::Property(member) => (member, ExtensionKind::Property),
                CallableTarget::TypeAlias(_) => return None,
            };
            scope.matches(&name).then_some((target, name, import))
        })
        .collect();
    let targets: Vec<_> = found.iter().map(|(target, ..)| *target).collect();
    let accepted = vlie_infer::extensions_accepting(db, func, receiver.ty, &targets);
    found
        .into_iter()
        .zip(accepted)
        .filter(|(_, accepted)| *accepted)
        .filter_map(|(((member, kind), name, import), _)| {
            let project = !matches!(member.owner.origin(db), DeclOrigin::Bytecode);
            let score = if project || import.is_none() {
                extension_score(&name)
            } else {
                UNIMPORTED
            };
            let (mut item, parameters) = item(site, member, kind, name)?;
            item.import = import;
            item.score += score + expected_match(site, member);
            Some(Extension { item, parameters })
        })
        .collect()
}

/// The top-level functions and properties in scope that `::name` can refer
/// to: those of the file's package, its imports and the packages Kotlin
/// imports into every file.
pub(super) fn references(site: &Site<'_>, typed: &str) -> Vec<CompletionItem> {
    let (db, file) = (site.access.db, site.access.file);
    let scope = Scope::of(site, typed);
    let mut packages: FxHashSet<SmolStr> = scope
        .implicit
        .iter()
        .map(|&package| SmolStr::new_static(package))
        .collect();
    packages.insert(scope.package.clone());
    packages.extend(scope.imports.packages());
    kotlin_callables(db, file, CallableLookup::Packages(&packages))
        .into_iter()
        .filter(|found| !found.is_extension)
        .filter_map(|found| {
            let (name, None) = scope.name(&found) else {
                return None;
            };
            if !scope.matches(&name) {
                return None;
            }
            let (member, kind) = match found.target {
                CallableTarget::Function(member) => (member, ExtensionKind::Function),
                CallableTarget::Property(member) => (member, ExtensionKind::Property),
                CallableTarget::TypeAlias(_) => return None,
            };
            let (mut item, _) = item(site, member, kind, name)?;
            item.snippet = None;
            item.score += IN_SCOPE + expected_match(site, member);
            Some(item)
        })
        .collect()
}

fn expected_match<'db>(site: &Site<'db>, member: MemberId<'db>) -> i32 {
    site.expected.map_or(0, |expected: Type<'db>| {
        super::expected::member_match(&site.access, member, expected)
    })
}

/// The item of the top-level declaration `member`, which the file calls
/// `name`: its Kotlin signature, without the extension receiver, and the
/// types of its value parameters.
fn item<'db>(
    site: &Site<'db>,
    member: MemberId<'db>,
    kind: ExtensionKind,
    name: SmolStr,
) -> Option<(CompletionItem, Vec<String>)> {
    let (db, view) = (site.access.db, site.access.view);
    let decl = type_decl(db, view, member.owner);
    let found = decl.member(db, member.index)?;
    let declared_type = || match member.owner.origin(db) {
        // A source file's facade numbers its members as the file's items.
        DeclOrigin::Source(file) => {
            let tree = vlie_def::declarations_in(db, view, db.lookup_file(file)?);
            match tree.items.get(member.index as usize)? {
                Item::Function(function) => function.return_type.clone(),
                Item::Property(property) => property.type_ref.clone(),
                _ => None,
            }
        }
        _ => decl
            .kotlin_return_type(member.index)
            .or_else(|| decl.member_type_ref(db, member.index)),
    };
    let declared_type = || declared_type().map(|ty| type_ref_text(&ty, true));
    let mut parameters = Vec::new();
    let (kind, detail, snippet, symbol) = match kind {
        ExtensionKind::Function => {
            let (_, params) = crate::signature::call_parameters(db, view, member, true);
            let shown: Vec<String> = params
                .iter()
                .map(|(name, ty)| param_text(name.as_deref(), ty, true))
                .collect();
            parameters = params
                .iter()
                .map(|(_, ty)| type_ref_text(ty, true))
                .collect();
            let shown = shown.join(", ");
            let detail = match declared_type() {
                Some(returns) => format!("({shown}): {returns}"),
                None => format!("({shown})"),
            };
            (
                CompletionKind::Function,
                Some(detail),
                Some(method_snippet(&name, &params, true)),
                DefKind::Function(member),
            )
        }
        ExtensionKind::Property => (
            CompletionKind::Property,
            declared_type(),
            None,
            DefKind::Property(member),
        ),
    };
    let item = CompletionItem {
        label: name,
        kind,
        detail,
        snippet,
        import: None,
        insert: None,
        deprecated: found
            .annotations
            .iter()
            .any(|a| a.simple_name_is("Deprecated")),
        target: def_target(db, &symbol),
        symbol: SymbolId::of_in(db, view.declared(), &symbol),
        remove: None,
        stub: None,
        score: 0,
    };
    Some((item, parameters))
}

/// The item of an extension, with what tells its overloads apart.
struct Extension {
    item: CompletionItem,
    /// The types of its value parameters.
    parameters: Vec<String>,
}

/// Add to `found`, the members of a receiver, the `extensions` on it that no
/// member of the same signature hides. Of those with one name, import and
/// parameter types the first is kept, the one on the nearest receiver class.
fn add_unhidden(found: &mut Vec<CompletionItem>, extensions: Vec<Extension>) {
    let mut members: FxHashMap<&str, Vec<Option<&str>>> = FxHashMap::default();
    for member in found.iter() {
        members
            .entry(member.label.as_str())
            .or_default()
            .push(member.detail.as_deref());
    }
    let mut signatures = FxHashSet::default();
    let unhidden: Vec<CompletionItem> = extensions
        .into_iter()
        .filter(|Extension { item, .. }| {
            members
                .get(item.label.as_str())
                .is_none_or(|details| !details.contains(&item.detail.as_deref()))
        })
        .filter(|Extension { item, parameters }| {
            signatures.insert((
                item.label.clone(),
                item.kind,
                item.import.clone(),
                parameters.clone(),
            ))
        })
        .map(|extension| extension.item)
        .collect();
    found.extend(unhidden);
}

/// What a value offers after `.`, `?.` or `::`: the members of each class its
/// type stands for, `statics` as [`super::members`] reads it, and in a Kotlin
/// file the extensions that take it.
pub(super) fn value_members<'db>(
    site: &Site<'db>,
    owner: Option<TypeId<'db>>,
    value: Option<&Value<'db>>,
    statics: Option<bool>,
    typed: &str,
) -> Vec<CompletionItem> {
    let db = site.access.db;
    let kotlin = site.access.file.language(db) != Language::Java;
    let mut classes: Vec<TypeId<'db>> = owner.into_iter().collect();
    // Java casts to an intersection too.
    if let Some(value) =
        value.filter(|value| kotlin || matches!(value.ty.kind(db), TypeKind::Intersection(_)))
    {
        for class in member_classes(db, site.access.view, value.ty) {
            if !classes.contains(&class) {
                classes.push(class);
            }
        }
    }
    let mut found: Vec<CompletionItem> = classes
        .into_iter()
        .flat_map(|class| members(site, class, statics))
        .collect();
    if kotlin && let Some(value) = value.filter(|value| !value.is_super) {
        let mut schema_names = FxHashSet::default();
        if statics == Some(false) {
            for item in super::schema_items(site, value.ty) {
                if !found.iter().any(|existing| {
                    existing.label == item.label
                        && matches!(
                            existing.kind,
                            CompletionKind::Property | CompletionKind::Field
                        )
                }) {
                    schema_names.insert(item.label.clone());
                    found.push(item);
                }
            }
        }
        let mut extensions = extensions(site, value, typed);
        extensions.retain(|extension| {
            extension.item.kind != CompletionKind::Property
                || !schema_names.contains(&extension.item.label)
        });
        add_unhidden(&mut found, extensions);
    }
    found
}

/// What a Kotlin type name reaches as a value: the members and extensions of
/// its companion object, or the extensions of the object it names.
pub(super) fn object_members<'db>(
    site: &Site<'db>,
    owner: TypeId<'db>,
    func: Option<FunctionLoc<'db>>,
    prefix: &str,
) -> Vec<CompletionItem> {
    let db = site.access.db;
    let companion = vlie_def::companion_type_id_in(db, site.access.view, owner);
    let object = companion.or_else(|| {
        let kind = crate::navigation::type_decl(db, site.access.view, owner).kind(db);
        matches!(
            kind,
            vlie_def::DeclKind::Object | vlie_def::DeclKind::CompanionObject
        )
        .then_some(owner)
    });
    let Some(object) = object else {
        return Vec::new();
    };
    let mut found =
        companion.map_or_else(Vec::new, |companion| members(site, companion, Some(false)));
    let value = Value::of_class(db, site.access.view, func, object);
    let extensions = extensions(site, &value, prefix);
    add_unhidden(&mut found, extensions);
    found
}

/// Whether the `::` token starts its callable reference.
pub(super) fn unqualified_reference(operator: &SyntaxToken) -> bool {
    operator.parent().is_some_and(|parent| {
        parent.kind() == SyntaxKind::KT_CALLABLE_REF
            && parent
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| !t.kind().is_trivia())
                .as_ref()
                == Some(operator)
    })
}

/// The candidates of `found` a `::` can refer to: a Java method, or a Kotlin
/// function or property.
pub(super) fn references_only(found: Vec<CompletionItem>, kotlin: bool) -> Vec<CompletionItem> {
    found
        .into_iter()
        .filter(|item| match item.kind {
            CompletionKind::Method | CompletionKind::Function => true,
            CompletionKind::Property | CompletionKind::Field => kotlin,
            _ => false,
        })
        .map(|mut item| {
            item.snippet = None;
            item
        })
        .collect()
}

/// What a Kotlin `::name` can refer to: the local functions, the functions
/// and properties of the classes around the cursor, and the top-level ones
/// in scope.
pub(super) fn callable_references(
    site: &Site<'_>,
    root: &SyntaxNode,
    at: TextSize,
    prefix: &str,
) -> Vec<CompletionItem> {
    let last = significant_token_before(root, at);
    let gap = TextRange::new(last.as_ref().map_or(at, |t| t.text_range().end()), at);
    let (db, file) = (site.access.db, site.access.file);
    // A local variable has no reference, a local function has one.
    let mut found =
        crate::cursor_scope::cursor_scope(db, file, root, gap).map_or_else(Vec::new, |cursor| {
            let mut visible = vlie_resolve::visible_names_at(
                db,
                cursor.func,
                cursor.scope,
                vlie_resolve::Namespace::Value,
                None,
                &vlie_infer::InferredFacts,
            );
            visible.retain(|candidate| declares_function(db, cursor.func, candidate));
            let mut functions = locals(site, root, at, last.as_ref(), &cursor, &visible);
            for function in &mut functions {
                function.kind = CompletionKind::Function;
            }
            functions
        });
    for &class in &site.access.classes {
        found.extend(members(site, class, None));
    }
    found.extend(references(site, prefix));
    references_only(found, true)
}

/// Whether the local `candidate`, visible in the body of `func`, is a local
/// function.
fn declares_function<'db>(
    db: &'db dyn Db,
    func: vlie_hir::FunctionLoc<'db>,
    candidate: &vlie_resolve::CompletionCandidate<'db>,
) -> bool {
    let (func, binding) = match candidate.kind {
        CompletionCandidateKind::Local(binding) => (func, binding),
        CompletionCandidateKind::Captured { owner, binding } => (owner, binding),
        _ => return false,
    };
    vlie_hir::function_body(db, func)
        .source_map
        .binding_source(binding)
        .and_then(Option::as_ref)
        .is_some_and(|ptr| ptr.kind() == SyntaxKind::KT_FUN_DECL)
}

#[cfg(test)]
mod tests {
    use vlie_common::Language;
    use vlie_salsa::TestDb;

    use super::super::tests::{end_of, labels};
    use super::super::{Completions, completion};
    use super::*;

    /// The completions after `site` in the last of `files`, with the
    /// standard library's slice on the classpath.
    fn complete(files: &[&str], site: &str) -> Completions {
        let mut db = TestDb::new();
        let added: Vec<_> = files
            .iter()
            .map(|text| db.add_file_lang(text, Language::Kotlin).0)
            .collect();
        db.seal_workspace();
        crate::callables::tests::use_fixture_archives(&mut db);
        let (Some(&file), Some(text)) = (added.last(), files.last()) else {
            panic!("a file to complete in");
        };
        completion(db.db(), file, end_of(text, site))
    }

    fn item<'a>(found: &'a Completions, label: &str) -> &'a CompletionItem {
        found
            .items
            .iter()
            .find(|item| item.label == label)
            .unwrap_or_else(|| panic!("{label} is missing from {:?}", labels(found)))
    }

    const EXTENSIONS: &str = "\
package ext

fun <T> List<T>.second(): T = this[1]
val List<*>.half: Int get() = size / 2
fun String.shout(): String = this
fun String?.orBlank(): String = this ?: \"\"
fun <T : Number> T.twice(): T = this
private fun String.hidden() {}
";

    /// REQ-1352: `list.` offers the standard library's extensions and those
    /// the workspace declares elsewhere, with their imports.
    #[test]
    fn a_member_access_offers_extensions_with_their_imports() {
        let user = "package app\nfun f(list: List<Int>) {\n    list.\n}\n";
        let found = complete(&[EXTENSIONS, user], "list.");
        assert_eq!(item(&found, "map").import, None);
        let second = item(&found, "second");
        assert_eq!(second.import.as_deref(), Some("ext.second"));
        assert_eq!(second.kind, CompletionKind::Function);
        assert_eq!(second.detail.as_deref(), Some("(): T"));
        assert_eq!(second.snippet.as_deref(), Some("second()"));
        let half = item(&found, "half");
        assert_eq!(half.import.as_deref(), Some("ext.half"));
        assert_eq!(half.kind, CompletionKind::Property);
        assert_eq!(half.detail.as_deref(), Some("Int"));
        assert!(!labels(&found).contains(&"shout"), "{:?}", labels(&found));
        assert!(!labels(&found).contains(&"twice"), "{:?}", labels(&found));
    }

    #[test]
    fn an_imported_extension_needs_no_further_import() {
        let user = "package app\nimport ext.second\nimport ext.half as middle\n\
                    fun f(list: List<Int>) {\n    list.\n}\n";
        let found = complete(&[EXTENSIONS, user], "list.");
        assert_eq!(item(&found, "second").import, None);
        assert_eq!(item(&found, "middle").import, None);
        assert!(!labels(&found).contains(&"half"), "{:?}", labels(&found));
    }

    /// REQ-1352: the selector of a safe call sees the non-null receiver.
    /// An ordinary dot on the same nullable value only takes extensions
    /// that accept null.
    #[test]
    fn a_safe_call_offers_extensions_on_a_non_null_receiver() {
        let user = "package app\nfun f(text: String?) {\n    text?.\n}\n";
        let found = complete(&[EXTENSIONS, user], "text?.");
        assert!(
            found.items.iter().any(|item| {
                item.label == "shout" && item.import.as_deref() == Some("ext.shout")
            }),
            "{:?}",
            labels(&found)
        );
        item(&found, "orBlank");
        item(&found, "length");
        assert!(!labels(&found).contains(&"hidden"));

        let ordinary = "package app\nfun f(text: String?) {\n    text.\n}\n";
        let found = complete(&[EXTENSIONS, ordinary], "text.");
        item(&found, "orBlank");
        let names = labels(&found);
        assert!(!names.contains(&"shout"), "{names:?}");
        assert!(!names.contains(&"hidden"), "{names:?}");
    }

    #[test]
    fn a_smart_cast_receiver_offers_the_narrowed_type() {
        let user = "package app\nfun f(x: Any) {\n    if (x is String) {\n        x.\n    }\n}\n";
        let found = complete(&[EXTENSIONS, user], "        x.");
        item(&found, "length");
        item(&found, "shout");
        item(&found, "orBlank");
    }

    #[test]
    fn a_smart_cast_to_an_intersection_offers_every_part() {
        let user = "\
open class A { fun first() {} }
interface B { fun second() }
fun f(x: A) {
    if (x is B) {
        x.
    }
}
";
        let found = complete(&[user], "        x.");
        item(&found, "first");
        item(&found, "second");
    }

    #[test]
    fn a_callable_reference_offers_properties_and_extensions() {
        let user = "package app\nclass Foo(val prop: Int) { fun run() {} }\n\
                    fun Foo.extra() {}\nfun f() {\n    Foo::\n}\n";
        let found = complete(&[user], "Foo::\n".trim_end());
        assert_eq!(item(&found, "prop").kind, CompletionKind::Property);
        item(&found, "run");
        assert_eq!(item(&found, "extra").snippet, None);
    }

    #[test]
    fn a_reference_with_no_qualifier_offers_functions_and_properties_in_scope() {
        let other = "package app\nfun neighbor(n: Int) {}\nval shared = 1\n";
        let unimported = "package far\nfun distant() {}\n";
        let user = "package app\nclass C {\n    fun own() {}\n    fun f() {\n        \
                    val count = 1\n        fun inner() {}\n        ::\n    }\n}\n";
        let found = complete(&[other, unimported, user], "::");
        for name in ["neighbor", "shared", "own", "inner"] {
            item(&found, name);
        }
        assert_eq!(item(&found, "neighbor").snippet, None);
        let names = labels(&found);
        assert!(!names.contains(&"distant"), "{names:?}");
        assert!(!names.contains(&"count"), "{names:?}");
    }

    #[test]
    fn a_companion_and_an_object_offer_their_extensions() {
        let declared = "package app\nclass C { companion object }\nobject O\n\
                        fun C.Companion.make() {}\nfun O.go() {}\n";
        let companion = "package app\nfun f() {\n    C.\n}\n";
        item(&complete(&[declared, companion], "    C."), "make");
        let object = "package app\nfun f() {\n    O.\n}\n";
        item(&complete(&[declared, object], "    O."), "go");
    }

    #[test]
    fn a_member_hides_the_extension_of_its_signature() {
        let user = "class C { fun go() {} }\nfun C.go() {}\nfun C.go(n: Int) {}\n\
                    fun f(c: C) {\n    c.\n}\n";
        let found = complete(&[user], "    c.");
        let details: Vec<_> = found
            .items
            .iter()
            .filter(|item| item.label == "go")
            .map(|item| item.detail.as_deref())
            .collect();
        assert_eq!(details.len(), 2, "{details:?}");
    }

    #[test]
    fn a_receiver_with_no_class_of_its_own_offers_its_extensions() {
        let declared = "package ext\nfun Any?.tag() {}\nfun Int.doubled(): Int = this * 2\n\
                        fun (() -> Unit).twice() {}\nfun <T : CharSequence> T.self(): T = this\n";
        for (user, expected) in [
            ("fun <T> f(x: T) {\n    x.\n}\n", "tag"),
            ("fun <T : Any> f(x: T) {\n    x.\n}\n", "tag"),
            ("fun <T : CharSequence> f(x: T) {\n    x.\n}\n", "self"),
            ("fun f(x: Int) {\n    x.\n}\n", "doubled"),
            ("fun f() {\n    1.\n}\n", "doubled"),
            ("fun f(x: () -> Unit) {\n    x.\n}\n", "twice"),
            ("fun <T> f(x: T) {\n    x::\n}\n", "tag"),
        ] {
            let site = if user.contains("x::") {
                "x::"
            } else if user.contains("1.") {
                "    1."
            } else {
                "    x."
            };
            let found = complete(&[declared, user], site);
            assert!(
                found.items.iter().any(|item| item.label == expected),
                "{user}: {:?}",
                labels(&found)
            );
        }
    }

    #[test]
    fn a_reference_on_an_intersection_offers_every_part() {
        let user = "\
open class A { fun first() {} }
interface B { val second: Int; fun third() }
fun f(x: A) {
    if (x is B) {
        x::
    }
}
";
        let found = complete(&[user], "x::");
        for name in ["first", "second", "third"] {
            item(&found, name);
        }
    }

    #[test]
    fn an_escaped_name_is_inserted_in_backticks() {
        let declared = "package ext\nfun String.`when`(n: Int) {}\nfun `object`() {}\n";
        let user = "package app\nfun f(s: String) {\n    s.\n}\n";
        let found = complete(&[declared, user], "    s.");
        let when = item(&found, "when");
        assert_eq!(when.insert.as_deref(), Some("`when`"));
        assert_eq!(when.snippet.as_deref(), Some("`when`(${1:n})$0"));
        assert_eq!(when.import.as_deref(), Some("ext.`when`"));

        let imported = "package app\nimport ext.`when`\nfun f(s: String) {\n    s.\n}\n";
        let found = complete(&[declared, imported], "    s.");
        assert_eq!(item(&found, "when").import, None);

        let reference = "package app\nfun f() {\n    String::\n}\n";
        let found = complete(&[declared, reference], "String::");
        assert_eq!(item(&found, "when").insert.as_deref(), Some("`when`"));
        assert_eq!(item(&found, "when").snippet, None);

        let bare = "package ext\nfun g() {\n    ::\n}\n";
        let found = complete(&[declared, bare], "    ::");
        assert_eq!(item(&found, "object").insert.as_deref(), Some("`object`"));
    }

    #[test]
    fn overloads_of_an_extension_stay_apart() {
        let user = "class C\nfun C.go(a: Int) {}\nfun C.go(a: Int, b: Int) {}\n\
                    fun Any.go(x: Int) {}\nfun f(c: C) {\n    c.\n}\n";
        let found = complete(&[user], "    c.");
        let snippets: Vec<_> = found
            .items
            .iter()
            .filter(|item| item.label == "go")
            .map(|item| item.snippet.as_deref())
            .collect();
        assert_eq!(
            snippets,
            [Some("go(${1:a})$0"), Some("go(${1:a}, ${2:b})$0")]
        );
    }

    #[test]
    fn a_java_intersection_cast_offers_every_part() {
        let text = "\
class A {
    interface B { void second(); }
    interface C { void third(); }
    void f(Object o) {
        var both = (B & C) o;
        both.
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = completion(db.db(), file, end_of(text, "both."));
        item(&found, "second");
        item(&found, "third");
    }
}
