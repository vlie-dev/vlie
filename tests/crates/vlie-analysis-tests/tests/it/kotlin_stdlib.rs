// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_analysis_symbols::kotlin_stdlib::{CalleeKind, StdlibCallee, callee_of, entries, lookup};
use vlie_binary_archives::{JarClassIndex, JarReader};
use vlie_binary_declarations::KotlinMemberInfo;

fn callee(kind: CalleeKind, name: &str, receiver: Option<&str>, params: &[&str]) -> StdlibCallee {
    StdlibCallee {
        kind,
        name: SmolStr::new(name),
        receiver: receiver.map(SmolStr::new),
        params: params.iter().map(|p| SmolStr::new(*p)).collect(),
    }
}

#[test]
fn no_two_entries_share_a_key_or_an_id() {
    let mut keys = FxHashSet::default();
    let mut ids = FxHashSet::default();
    for entry in entries() {
        assert!(
            keys.insert((entry.kind, entry.name, entry.receiver, entry.params)),
            "duplicate key: {}",
            entry.id
        );
        assert!(ids.insert(entry.id), "duplicate id: {}", entry.id);
    }
}

#[test]
fn lookup_finds_each_entry_by_its_own_key() {
    for entry in entries() {
        let key = callee(entry.kind, entry.name, entry.receiver, entry.params);
        assert_eq!(lookup(&key), Some(entry), "{}", entry.id);
    }
}

#[test]
fn lookup_separates_overloads_by_parameter_shape() {
    let plain = callee(
        CalleeKind::Function,
        "kotlin.collections.first",
        Some("kotlin.collections.Iterable"),
        &[],
    );
    let with_predicate = callee(
        CalleeKind::Function,
        "kotlin.collections.first",
        Some("kotlin.collections.Iterable"),
        &["kotlin.Function1"],
    );
    assert_eq!(lookup(&plain).map(|f| f.id), Some("Iterable.first"));
    assert_eq!(
        lookup(&with_predicate).map(|f| f.id),
        Some("Iterable.first(Function1)")
    );
}

#[test]
fn a_user_defined_function_with_a_stdlib_name_does_not_match() {
    let user_first = callee(
        CalleeKind::Function,
        "com.example.first",
        Some("kotlin.collections.Iterable"),
        &[],
    );
    assert_eq!(lookup(&user_first), None);
    let user_let = callee(
        CalleeKind::Function,
        "app.let",
        Some("kotlin.Any"),
        &["kotlin.Function1"],
    );
    assert_eq!(lookup(&user_let), None);
}

#[test]
fn a_stdlib_name_with_another_receiver_or_shape_does_not_match() {
    let other_receiver = callee(
        CalleeKind::Function,
        "kotlin.collections.first",
        Some("com.example.Tree"),
        &[],
    );
    assert_eq!(lookup(&other_receiver), None);
    let other_shape = callee(
        CalleeKind::Function,
        "kotlin.collections.first",
        Some("kotlin.collections.Iterable"),
        &["kotlin.Int"],
    );
    assert_eq!(lookup(&other_shape), None);
}

/// Every callee the standard library jar declares, from its facade classes,
/// built-in classes and class files.
fn stdlib_callees(jar: &std::path::Path) -> FxHashSet<StdlibCallee> {
    let index = JarClassIndex::build_from_path(jar, None).expect("the jar is readable");
    let mut reader = JarReader::from_path(jar).expect("the jar opens");
    let mut stubs = Vec::new();
    for (fqn, entry) in index.iter() {
        if let Some(stub) = index.builtin_stub(fqn) {
            stubs.push(stub.clone());
        } else if let Ok(stub) = reader.read_class(entry.path()) {
            stubs.push(stub);
        }
    }
    let mut out = FxHashSet::default();
    for stub in &stubs {
        let Some(info) = stub.kotlin_info.as_ref() else {
            continue;
        };
        let class = stub.fqn.replace('$', ".");
        let package = class.rsplit_once('.').map_or("", |(package, _)| package);
        let container = if info.is_file_facade { package } else { &class };
        for member in &stub.members {
            match member.kotlin_info.as_ref() {
                Some(KotlinMemberInfo::Function(f)) => {
                    out.insert(StdlibCallee::of_function(container, f));
                }
                Some(KotlinMemberInfo::Property(p)) => {
                    out.insert(StdlibCallee::of_property(container, p));
                }
                Some(KotlinMemberInfo::Constructor(c)) => {
                    out.insert(StdlibCallee::of_constructor(&class, c));
                }
                _ => {}
            }
        }
    }
    out
}

#[test]
fn every_entry_resolves_against_the_stdlib() {
    let jar = vlie_binary_archives::detect_kotlin_stdlib();
    if vlie_test_support::lacks("the Kotlin standard library jar", jar.is_some()) {
        return;
    }
    let declared = stdlib_callees(&jar.expect("checked above"));
    let missing: Vec<&str> = entries()
        .iter()
        .filter(|entry| {
            !declared.contains(&callee(
                entry.kind,
                entry.name,
                entry.receiver,
                entry.params,
            ))
        })
        .map(|entry| entry.id)
        .collect();
    assert!(
        missing.is_empty(),
        "not declared by the stdlib: {missing:#?}"
    );
}

fn jar_entry(jar: std::path::PathBuf) -> vlie_salsa::JarEntry {
    use std::hash::{Hash, Hasher};
    let bytes = std::fs::read(&jar).expect("the jar is readable");
    let mut hash = [0u8; 16];
    for (seed, half) in hash.chunks_mut(8).enumerate() {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        seed.hash(&mut hasher);
        bytes.hash(&mut hasher);
        half.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    vlie_salsa::JarEntry::new(jar, hash)
}

/// The entry ids of the stdlib calls in top-level function `top_level` of
/// `source`, which is compiled over the real standard library.
fn stdlib_calls_in(source: &str, top_level: u32) -> Option<(usize, Vec<&'static str>)> {
    let stdlib = vlie_binary_archives::detect_kotlin_stdlib();
    if vlie_test_support::lacks("the Kotlin standard library jar", stdlib.is_some()) {
        return None;
    }
    let jdk = vlie_binary_archives::jdk_jar_entry();
    if vlie_test_support::lacks("a JDK (JAVA_HOME)", jdk.is_some()) {
        return None;
    }
    let (mut db, file) = vlie_test_mocks::TestDb::single_kotlin(source);
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from([
        jdk.expect("checked above").clone(),
        jar_entry(stdlib.expect("checked above")),
    ]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let function = vlie_hir_queries::FunctionLoc::of_member(
        db,
        file.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        0,
    );
    let result = vlie_inference_bodies::inference(db, function);
    let defs: Vec<vlie_hir_queries::DefId<'_>> = result
        .call_resolutions
        .iter()
        .map(|(_, def)| *def)
        .chain(result.field_resolutions.iter().map(|(_, def)| *def))
        .chain(result.path_resolutions.iter().map(|(_, def)| *def))
        .chain(result.constructor_resolutions().iter().map(|(_, def)| *def))
        .collect();
    let resolved = defs.len();
    let mut ids: Vec<&'static str> = defs
        .iter()
        .filter_map(|def| callee_of(db, *def))
        .filter_map(|callee| lookup(&callee))
        .map(|entry| entry.id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    Some((resolved, ids))
}

#[test]
fn a_resolved_stdlib_call_finds_its_entry() {
    let Some((_, ids)) = stdlib_calls_in(
        "fun f(xs: List<Int>, s: String) {\n\
         xs.first()\n\
         xs.filter { it > 0 }\n\
         s.let { it }\n\
         }",
        0,
    ) else {
        return;
    };
    // `first` on a `List` is the `List` overload or the `Iterable` one.
    let (first, rest): (Vec<_>, Vec<_>) = ids.iter().partition(|id| id.ends_with(".first"));
    assert_eq!(rest, ["Iterable.filter", "let"]);
    assert!(
        matches!(first.as_slice(), ["List.first"] | ["Iterable.first"]),
        "{first:?}"
    );
}

#[test]
fn a_user_defined_first_extension_finds_no_entry() {
    let Some((resolved, ids)) = stdlib_calls_in(
        "fun <T> List<T>.first(): T = this[0]\n\
         fun <T> T.let(block: (T) -> Unit) {}\n\
         fun f(xs: List<Int>) {\n\
         xs.first()\n\
         xs.let { }\n\
         }",
        2,
    ) else {
        return;
    };
    assert!(resolved >= 2, "both calls resolve, got {resolved}");
    assert!(ids.is_empty(), "a user declaration matched: {ids:?}");
}

#[test]
fn members_properties_and_constructors_find_their_entries() {
    let Some((_, ids)) = stdlib_calls_in(
        "fun f(xs: List<Int>, ys: Set<Int>, m: Map<String, Int>, s: String) {\n\
         xs.size\n\
         xs.isEmpty()\n\
         ys.size\n\
         ys.isEmpty()\n\
         m.size\n\
         m.isEmpty()\n\
         m.getOrDefault(\"a\", 1)\n\
         s.length\n\
         val p = Pair(1, 2)\n\
         }",
        0,
    ) else {
        return;
    };
    assert_eq!(
        ids,
        [
            "List.isEmpty",
            "List.size",
            "Map.getOrDefault",
            "Map.isEmpty",
            "Map.size",
            "Pair",
            "Set.isEmpty",
            "Set.size",
            "String.length",
        ]
    );
}

#[test]
fn the_most_specific_extension_overload_finds_its_entry() {
    let Some((_, ids)) = stdlib_calls_in(
        "fun f(xs: List<Int>) {\n\
         xs.filter { it > 0 }.count()\n\
         xs.last { it > 0 }\n\
         with(xs) { size }\n\
         requireNotNull(xs.firstOrNull())\n\
         }",
        0,
    ) else {
        return;
    };
    for expected in ["Collection.count", "List.last(Function1)", "with"] {
        assert!(ids.contains(&expected), "{expected} missing from {ids:?}");
    }
    assert!(
        ids.iter().any(|id| id.starts_with("requireNotNull")),
        "{ids:?}"
    );
}

#[test]
fn cyclic_type_parameter_upper_bounds_resolve_to_any() {
    use vlie_binary_declarations::kotlin_model::{
        KotlinClassifier, KotlinFunction, KotlinType, KotlinTypeParameter,
    };

    let param_ty = |id| KotlinType {
        classifier: KotlinClassifier::TypeParameter {
            id,
            name: SmolStr::new(format!("T{id}")),
        },
        arguments: Vec::new(),
        nullable: false,
        definitely_non_null: false,
        suspend: false,
        flexible_upper_bound: None,
        outer: None,
        abbreviation: None,
        annotations: Vec::new(),
        is_raw: false,
        raw_class_id: None,
    };
    let params = [
        KotlinTypeParameter {
            id: 1,
            name: SmolStr::new("A"),
            variance: vlie_binary_declarations::KotlinVariance::Invariant,
            reified: false,
            upper_bounds: vec![param_ty(2)],
            annotations: Vec::new(),
        },
        KotlinTypeParameter {
            id: 2,
            name: SmolStr::new("B"),
            variance: vlie_binary_declarations::KotlinVariance::Invariant,
            reified: false,
            upper_bounds: vec![param_ty(1)],
            annotations: Vec::new(),
        },
    ];
    let function = KotlinFunction {
        name: "cycle".into(),
        visibility: Default::default(),
        modality: Default::default(),
        member_kind: Default::default(),
        modifiers: Default::default(),
        type_parameters: params.to_vec(),
        receiver: Some(param_ty(1)),
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters: Vec::new(),
        return_type: param_ty(1),
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    };
    assert_eq!(
        StdlibCallee::of_function("kotlin", &function)
            .receiver
            .as_deref(),
        Some("kotlin.Any")
    );
}
