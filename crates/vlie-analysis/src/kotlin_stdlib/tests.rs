// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashSet;
use vlie_stubs::{JarClassIndex, JarReader};

use super::*;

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

#[test]
fn an_entry_newer_than_the_api_version_is_not_offered() {
    let if_empty = lookup(&callee(
        CalleeKind::Function,
        "kotlin.text.ifEmpty",
        Some("kotlin.CharSequence"),
        &["kotlin.Function0"],
    ))
    .expect("ifEmpty is in the table");
    assert_eq!(if_empty.since, KotlinVersion::V1_3);
    assert!(!if_empty.offered_at(KotlinVersion::new(1, 2)));
    assert!(if_empty.offered_at(KotlinVersion::V1_3));
    assert!(if_empty.offered_at(KotlinVersion::LATEST));

    let associate_with = lookup(&callee(
        CalleeKind::Function,
        "kotlin.collections.associateWith",
        Some("kotlin.collections.Iterable"),
        &["kotlin.Function1"],
    ))
    .expect("associateWith is in the table");
    assert!(!associate_with.offered_at(KotlinVersion::new(1, 2)));
    assert!(associate_with.offered_at(KotlinVersion::V1_3));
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
    let jar = vlie_stubs::detect_kotlin_stdlib();
    if vlie_common::testing::lacks("the Kotlin standard library jar", jar.is_some()) {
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
    let stdlib = vlie_stubs::detect_kotlin_stdlib();
    if vlie_common::testing::lacks("the Kotlin standard library jar", stdlib.is_some()) {
        return None;
    }
    let jdk = vlie_stubs::jdk_jar_entry();
    if vlie_common::testing::lacks("a JDK (JAVA_HOME)", jdk.is_some()) {
        return None;
    }
    let (mut db, file) = vlie_salsa::TestDb::single_kotlin(source);
    let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from([
        jdk.expect("checked above").clone(),
        jar_entry(stdlib.expect("checked above")),
    ]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db = db.db();
    let function = vlie_hir::FunctionLoc::of_member(
        db,
        file.file_id(db),
        vlie_def::ItemLoc::top_level(top_level),
        0,
    );
    let result = vlie_infer::inference(db, function);
    let defs: Vec<vlie_hir::DefId<'_>> = result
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
fn the_api_version_is_the_kotlinc_api_version_else_the_language_version() {
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};
    let (mut db, file) = vlie_salsa::TestDb::single_kotlin("fun f() {}");
    let id = CompilationId {
        module: ":m".into(),
        name: "main".into(),
    };
    let compilation = |options: KotlincOptions| Compilation {
        kotlinc: Some(std::sync::Arc::new(options)),
        ..Compilation::default()
    };
    let only_language = KotlincOptions::parse(&["-language-version".into(), "2.0".into()]);
    let both = KotlincOptions::parse(&[
        "-language-version".into(),
        "2.0".into(),
        "-api-version".into(),
        "1.2".into(),
    ]);
    let file_id = file.file_id(db.db());
    for (options, expected) in [
        (only_language, KotlinVersion::new(2, 0)),
        (both, KotlinVersion::new(1, 2)),
    ] {
        let by_file = std::collections::BTreeMap::from([(file_id, id.clone())]);
        let compilations = std::collections::BTreeMap::from([(id.clone(), compilation(options))]);
        let input = FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(input);
        assert_eq!(api_version(db.db(), file_id), expected);
    }
    let if_empty = lookup(&callee(
        CalleeKind::Function,
        "kotlin.text.ifEmpty",
        Some("kotlin.CharSequence"),
        &["kotlin.Function0"],
    ))
    .expect("ifEmpty is in the table");
    assert!(!if_empty.offered_at(api_version(db.db(), file_id)));
}

/// A function the standard library's sources declare.
struct SourceFn {
    name: String,
    receiver: Option<String>,
    params: usize,
    since: KotlinVersion,
}

/// The text up to the `close` that balances the `open` the text starts after,
/// and what follows it. Generic arguments, parentheses and braces nest.
fn balanced(text: &str, close: char) -> Option<(&str, &str)> {
    let mut depth = 0usize;
    for (at, c) in text.char_indices() {
        match c {
            '<' | '(' | '{' | '[' => depth += 1,
            '>' | ')' | '}' | ']' if c == close && depth == 0 => {
                return Some((&text[..at], &text[at + 1..]));
            }
            '>' | ')' | '}' | ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    None
}

/// The simple class name of the type `text` writes: no arguments, no `?`.
fn simple_type(text: &str) -> String {
    let text = text.trim();
    let end = text.find(['<', '?']).unwrap_or(text.len());
    text[..end].rsplit('.').next().unwrap_or("").to_string()
}

/// The function declared at the start of `text`, which follows `fun `.
fn parse_fun(text: &str, since: KotlinVersion) -> Option<SourceFn> {
    let text = text.trim_start();
    let text = match text.strip_prefix('<') {
        Some(rest) => balanced(rest, '>')?.1,
        None => text,
    };
    let (head, rest) = text.split_once('(')?;
    let (params, _) = balanced(rest, ')')?;
    let head = head.trim();
    // `Receiver<T>.name`: the last `.` outside the type's arguments.
    let mut depth = 0usize;
    let mut split = None;
    for (at, c) in head.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            '.' if depth == 0 => split = Some(at),
            _ => {}
        }
    }
    let (receiver, name) = match split {
        Some(at) => (Some(simple_type(&head[..at])), &head[at + 1..]),
        None => (None, head),
    };
    let params = params.trim().trim_end_matches(',').trim();
    let mut depth = 0usize;
    let mut count = usize::from(!params.is_empty());
    for c in params.chars() {
        match c {
            '<' | '(' | '{' | '[' => depth += 1,
            '>' | ')' | '}' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => count += 1,
            _ => {}
        }
    }
    Some(SourceFn {
        name: name.trim().to_string(),
        receiver,
        params: count,
        since,
    })
}

/// Every function the Kotlin source file `text` declares, with its
/// `@SinceKotlin` version (1.0 without one).
fn source_fns(text: &str) -> Vec<SourceFn> {
    let mut out = Vec::new();
    let mut since = KotlinVersion::MIN;
    let lines: Vec<&str> = text.lines().collect();
    for (at, line) in lines.iter().enumerate() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("@SinceKotlin(\"") {
            if let Some(version) = rest.split('"').next().and_then(KotlinVersion::of_release) {
                since = version;
            }
            continue;
        }
        if line.starts_with('@')
            || line.starts_with("/*")
            || line.starts_with('*')
            || line.starts_with("//")
            || line.is_empty()
        {
            continue;
        }
        if let Some(fun_at) = line
            .match_indices("fun ")
            .map(|(i, _)| i)
            .find(|i| *i == 0 || !line[..*i].ends_with(|c: char| c.is_alphanumeric()))
        {
            // The signature may continue on the following lines.
            let signature = lines[at..lines.len().min(at + 40)]
                .iter()
                .map(|l| l.trim())
                .collect::<Vec<_>>()
                .join(" ");
            let start = signature.find(&line[fun_at..]).unwrap_or(0) + 4;
            out.extend(parse_fun(&signature[start..], since));
        }
        since = KotlinVersion::MIN;
    }
    out
}

#[test]
fn every_entry_since_is_the_version_the_stdlib_sources_declare() {
    let jar = vlie_stubs::detect_kotlin_stdlib();
    if vlie_common::testing::lacks("the Kotlin standard library jar", jar.is_some()) {
        return;
    }
    let jar = std::fs::canonicalize(jar.expect("checked above")).expect("the jar exists");
    let stem = jar
        .file_stem()
        .expect("the jar has a name")
        .to_string_lossy();
    let sources = jar.with_file_name(format!("{stem}-sources.jar"));
    if vlie_common::testing::lacks("the Kotlin standard library sources jar", sources.is_file()) {
        return;
    }
    let mut archive = vlie_stubs::open_archive(&sources).expect("the sources jar opens");
    let mut declared: Vec<SourceFn> = Vec::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).expect("the entry reads");
        if !file.name().is_ok_and(|name| name.ends_with(".kt")) {
            continue;
        }
        let mut text = String::new();
        if std::io::Read::read_to_string(&mut file, &mut text).is_ok() {
            declared.extend(source_fns(&text));
        }
    }
    let mut wrong = Vec::new();
    for entry in entries().iter().filter(|e| e.kind == CalleeKind::Function) {
        let name = entry.name.rsplit('.').next().unwrap_or("");
        let receiver = entry
            .receiver
            .map(|receiver| receiver.rsplit('.').next().unwrap_or(""));
        let candidates: Vec<&SourceFn> = declared
            .iter()
            .filter(|decl| {
                decl.name == name
                    && decl.params == entry.params.len()
                    && match (&decl.receiver, receiver) {
                        (None, None) => true,
                        // A receiver that is a type parameter, `T.let`.
                        (Some(r), Some(_)) if r.len() <= 2 => true,
                        (Some(r), Some(e)) => r == e || (e == "Any" && r.len() <= 2),
                        _ => false,
                    }
            })
            .collect();
        if !candidates.iter().any(|decl| decl.since == entry.since) {
            let found: Vec<_> = candidates.iter().map(|d| d.since).collect();
            wrong.push(format!(
                "{}: {:?}, sources say {found:?}",
                entry.id, entry.since
            ));
        }
    }
    assert!(wrong.is_empty(), "wrong `since`:\n{}", wrong.join("\n"));
}

#[test]
fn cyclic_type_parameter_upper_bounds_resolve_to_any() {
    use vlie_stubs::{KotlinClassifier, KotlinType, KotlinTypeParameter};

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
    };
    let params = [
        KotlinTypeParameter {
            id: 1,
            name: SmolStr::new("A"),
            variance: vlie_stubs::KotlinVariance::Invariant,
            reified: false,
            upper_bounds: vec![param_ty(2)],
            annotations: Vec::new(),
        },
        KotlinTypeParameter {
            id: 2,
            name: SmolStr::new("B"),
            variance: vlie_stubs::KotlinVariance::Invariant,
            reified: false,
            upper_bounds: vec![param_ty(1)],
            annotations: Vec::new(),
        },
    ];
    assert_eq!(class_of(&param_ty(1), &[&params]), "kotlin.Any");
}
