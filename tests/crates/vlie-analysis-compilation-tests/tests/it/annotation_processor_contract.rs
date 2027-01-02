// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_analysis_compilation::processing::*;
use vlie_binary_declarations::{ClassStub, TypeRef};
use vlie_declaration_index::ClassViewKey;
use vlie_diagnostics::DiagnosticKind;
use vlie_salsa::JavacOptions;

/// A compilation's service providers are those of the archives it reads,
/// in its order: `main` never reads the archive only `test` lists, and
/// `test` reads its own first, while a read no compilation makes takes
/// the pool. A provider that two archives list counts once, as
/// `ServiceLoader` loads it once.
#[test]
fn a_compilation_finds_the_providers_its_own_class_path_lists() {
    use std::collections::BTreeMap;

    use salsa::Setter as _;

    let mut reader = vlie_test_mocks::MemoryArchiveServiceReader::default();
    let mut archive = |name: &str, hash: [u8; 16], providers: &str| {
        let entry = vlie_salsa::JarEntry::new(format!("/virtual/{name}.jar").into(), hash);
        reader.insert(&entry, PROCESSOR, providers);
        entry
    };
    let (shared, tests_only) = (
        archive("shared", [1; 16], "a.Shared\n"),
        archive("tests", [2; 16], "b.Test\na.Shared\n"),
    );
    let (shared_path, tests_path) = (shared.path.clone(), tests_only.path.clone());
    let mut db = vlie_salsa::TestDb::new();
    let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![shared, tests_only]);
    let classpath = vlie_salsa::ClasspathInput::new(db.db_mut(), jars);
    db.db_mut().set_classpath(classpath);
    let (_, main_file) = db.add_java("class A {}");
    let (_, test_file) = db.add_java("class ATest {}");
    db.seal_workspace();
    let id = |name: &str| vlie_salsa::CompilationId {
        module: ":m".into(),
        name: name.into(),
    };
    let compilation = |archives: Vec<std::path::PathBuf>| vlie_salsa::Compilation {
        archives: Some(Arc::from(archives)),
        depends_on: Vec::new(),
        platform: None,
        patches: Default::default(),
        ..Default::default()
    };
    let by_file = BTreeMap::from([(main_file, id("main")), (test_file, id("test"))]);
    let compilations = BTreeMap::from([
        (id("main"), compilation(vec![shared_path.clone()])),
        (
            id("test"),
            compilation(vec![tests_path.clone(), shared_path]),
        ),
    ]);
    let input = vlie_salsa::FileCompilations::new(db.db(), by_file, compilations);
    db.db_mut().set_file_compilations(input);
    let providers = |db: &vlie_salsa::TestDb, name: Option<&str>| {
        let db = db.db();
        let view = name.map_or(ClassViewKey::POOL, |name| {
            ClassViewKey::of_compilation(db, id(name))
        });
        class_path_providers_with(db, view, PROCESSOR, &reader)
    };
    assert_eq!(providers(&db, Some("main")), strings(&["a.Shared"]));
    assert_eq!(
        providers(&db, Some("test")),
        strings(&["b.Test", "a.Shared"])
    );
    assert_eq!(providers(&db, None), strings(&["a.Shared", "b.Test"]));

    // A model that lists the other archive for `main` gives its providers.
    input.set_compilations(db.db_mut()).to(BTreeMap::from([(
        id("main"),
        compilation(vec![tests_path]),
    )]));
    assert_eq!(
        providers(&db, Some("main")),
        strings(&["b.Test", "a.Shared"])
    );
}

/// The interfaces of a processor can share supertypes at every level, so
/// a walk that reads one again on each path doubles at each level.
#[test]
fn shared_supertypes_are_read_once() {
    use std::cell::Cell;

    const LEVELS: usize = 60;
    let class = |interfaces: &[String]| ClassStub {
        interfaces: interfaces
            .iter()
            .map(|name| TypeRef::Single(SmolStr::new(name)))
            .collect(),
        ..ClassStub::default()
    };
    let loads = Cell::new(0);
    let load = |top: &'static str| {
        let loads = &loads;
        move |name: &str| {
            loads.set(loads.get() + 1);
            let level: usize = name[1..].parse().ok()?;
            let next = if level + 1 == LEVELS {
                vec![top.to_owned()]
            } else {
                vec![format!("a{}", level + 1), format!("b{}", level + 1)]
            };
            Some(Arc::new(class(&next)))
        }
    };
    let first = class(&["a0".to_owned(), "b0".to_owned()]);

    assert_eq!(is_processor(&first, load("java.lang.Object")), Some(false));
    assert_eq!(loads.get(), 2 * LEVELS);
    assert_eq!(is_processor(&first, load(PROCESSOR)), Some(true));
    assert_eq!(is_processor(&first, load("missing")), None);
}

/// A class whose signature gives its supertypes arguments names them in
/// another form, and a supertype that is no class names none.
#[test]
fn a_generic_supertype_leads_to_the_processor_interface() {
    let generic = |base: &str| TypeRef::Generic {
        base: SmolStr::new(base),
        args: Vec::new(),
        outer: None,
    };
    let extending = |superclass| ClassStub {
        superclass: Some(superclass),
        ..ClassStub::default()
    };
    let load = |name: &str| (name == "q.Base").then(|| Arc::new(extending(generic(PROCESSOR))));
    assert_eq!(
        is_processor(&extending(generic("q.Base")), load),
        Some(true)
    );
    let array = TypeRef::Array {
        inner: Box::new(generic("q.Base")),
        dims: 1,
    };
    assert_eq!(is_processor(&extending(array), load), Some(false));
}

fn strings(values: &[&str]) -> Vec<SmolStr> {
    values.iter().copied().map(SmolStr::new).collect()
}

#[test]
fn a_supported_string_is_a_pattern_as_javac_reads_it() {
    let read = |values: &[&str], source| {
        supported_strings(&strings(values), source)
            .map(pattern)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        read(&["*", "a.B", "a.*", "m/a.B", "m/*"], 25),
        [
            Pattern::All,
            Pattern::Some,
            Pattern::Some,
            Pattern::Some,
            Pattern::Some
        ]
    );
    assert_eq!(
        read(&["java.lang.*,javx.lang.*", "a*", "a.*.b", "class/a.B"], 25),
        [Pattern::None; 4]
    );
    // A currency sign starts a Java identifier, and a circled letter,
    // which Rust calls alphabetic, doesn't.
    assert_eq!(
        read(&["\u{20ac}.Price", "\u{24b6}.B"], 25),
        [Pattern::Some, Pattern::None]
    );
    // At source level 8 the module prefix is stripped before the check.
    assert_eq!(read(&["class/a.B"], 8), [Pattern::Some]);
    assert_eq!(
        supported_strings(&strings(&["m/*", "*"]), 8).collect::<Vec<_>>(),
        ["*"]
    );
}

#[test]
fn an_option_is_unmatched_only_where_no_processor_can_read_it() {
    let javac = JavacOptions::parse(&["-AunknownOption=123".to_string()]);
    let wildcard = || Supported {
        source_version: None,
        annotation_types: Some(strings(&["*"])),
        options: Some(strings(&["supportedOption"])),
    };
    let mut out = Processing::default();
    check_processors(&javac, &strings(&["P"]), [Some(wildcard())], 25, &mut out);
    assert_eq!(out.findings.len(), 1);
    assert!(out.findings[0].1[0].contains("[unknownOption]"));

    let reads = JavacOptions::parse(&["-AsupportedOption".to_string()]);
    let mut out = Processing::default();
    check_processors(&reads, &strings(&["P"]), [Some(wildcard())], 25, &mut out);
    assert!(out.findings.is_empty());
    assert!(
        out.decided
            .contains(&(DiagnosticKind::ProcessorUnmatchedOptions, None))
    );

    // A processor that overrides `getSupportedOptions` may read it.
    let overriding = Supported {
        options: None,
        ..wildcard()
    };
    let mut out = Processing::default();
    check_processors(
        &javac,
        &strings(&["P", "Q"]),
        [Some(wildcard()), Some(overriding)],
        25,
        &mut out,
    );
    assert!(
        out.findings.is_empty()
            && !out
                .decided
                .contains(&(DiagnosticKind::ProcessorUnmatchedOptions, None))
    );
}

#[test]
fn operands_keep_binary_and_canonical_owner_prefixes() {
    let mut db = vlie_salsa::TestDb::new();
    db.add_java("package p$q; class $Owner$Type { class Member {} }");
    db.seal_workspace();
    let sources = vlie_declaration_index::workspace_type_index(db.db());
    let archive = |name: &str| name == "l$ib.$Library$Nested";
    for name in [
        "p$q.$Owner$Type",
        "p$q.$Owner$Type.Member",
        "p$q.$Owner$Type$Member",
        "l$ib.$Library$Nested",
        "l$ib.$Library$Nested.Member",
        "l$ib.$Library$Nested$Member",
    ] {
        assert!(class_exists(&sources, archive, name), "{name}");
    }
    assert!(!class_exists(&sources, archive, "p.q.$Owner$Type"));
    assert!(!class_exists(&sources, archive, "l$ib.$Library.Missing"));
}

#[test]
fn a_decided_round_never_loads_another_processor() {
    let javac = JavacOptions::parse(&["-Akey".to_string()]);
    let first = Supported {
        annotation_types: Some(strings(&["module/*", "*"])),
        options: Some(strings(&["key"])),
        ..Default::default()
    };
    let processors = std::iter::once(Some(first)).chain(std::iter::once_with(|| {
        panic!("no further answer is needed")
    }));
    let mut out = Processing::default();
    check_processors(&javac, &strings(&["P", "Q"]), processors, 8, &mut out);
    assert!(out.findings.is_empty());
    assert!(
        out.decided
            .contains(&(DiagnosticKind::ProcessorUnmatchedOptions, None))
    );
}

#[test]
fn supported_strings_and_unmatched_options_keep_first_occurrence_order() {
    let javac = JavacOptions::parse(&["-Az", "-Aa", "-Az", "-Aused"].map(String::from));
    let first = Supported {
        annotation_types: Some(strings(&["b*", "a*", "b*", "*"])),
        options: Some(strings(&["used"])),
        ..Default::default()
    };
    let mut out = Processing::default();
    check_processors(&javac, &strings(&["P"]), [Some(first)], 25, &mut out);
    assert_eq!(out.findings.len(), 4);
    assert!(out.findings[0].1[0].contains("'b*'"));
    assert!(out.findings[1].1[0].contains("'a*'"));
    assert_eq!(
        out.findings[2].0,
        DiagnosticKind::ProcessorRedundantTypesWithWildcard
    );
    assert!(out.findings[3].1[0].contains("[z, a]"));
}
