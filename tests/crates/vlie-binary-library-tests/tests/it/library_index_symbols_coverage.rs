// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::time::{Duration, Instant};

use smol_str::SmolStr;
use tempfile::TempDir;
use vlie_binary_archives::JarClassIndex;
use vlie_binary_declarations::class_stub::{ClassStub, KotlinClassInfo, MemberKind, MemberStub};
use vlie_binary_declarations::kotlin_model::{
    JvmPropertySignature, KotlinClassifier, KotlinFunction, KotlinMemberInfo, KotlinMemberKind,
    KotlinModality, KotlinModifiers, KotlinProperty, KotlinType, KotlinTypeAlias, KotlinVisibility,
};
use vlie_library_index::cache_writer::{self, Queue};
use vlie_library_index::disk_cache::{
    archive_location, open_library_store, open_stub_cache, read_class_stub_from_cache,
    write_archive_indexes_with_leases, write_class_stubs_with_leases,
};
use vlie_library_index::flush_stub_cache;
use vlie_library_index::library_callables::{
    ANY_RECEIVER, CallablesBuilder, LibraryCallableKind, LibraryCallables,
};
use vlie_library_index::library_symbols::{
    LibrarySymbolEntry, LibrarySymbolIndex, LibrarySymbolKind, library_class_name,
};
use vlie_library_index::queries::{
    ClassReader, ReadError, cached_jar_symbol_index, classpath_class_index,
    classpath_class_references, has_kotlin_metadata, jar_callable_index, jar_class_index,
    jar_class_references, jar_module_name, jar_symbol_index, lookup_class_stub, set_memo_capacity,
};
use vlie_library_index::stub_memo::{Decoded, StubMemo};
use vlie_library_index::symbol_cache::{
    ArchiveEntry, ArchiveValue, read_archive_references, read_archive_symbols, read_kotlin_classes,
    write_archive_values_with_leases,
};
use vlie_salsa::{ClasspathInput, InternedPath, JarEntry, VlieDatabase};

use super::library_query_cache_identity::{jar_of_classes, minimal_class};

#[test]
fn library_symbols_and_callables_cover_filters_receivers_and_default_verification() {
    // 1. All 5 internal JDK package prefixes and special class names are filtered.
    for hidden in [
        "sun.misc.Unsafe",
        "com.sun.tools.Main",
        "jdk.internal.Access",
        "java.lang.invoke.MethodHandle",
        "javax.annotation.processing.Processor",
        "p.package-info",
        "module-info",
        "",
        "p.Outer$1",
        "p.Outer$1Local",
        "p.Outer$$Synthetic",
        "p.Outer$",
    ] {
        assert!(
            library_class_name(hidden).is_none(),
            "{hidden} must be hidden"
        );
    }

    // 2. `Kt` (len 2) is not a facade, while `FooKt` is; nested `$` converts to `.`.
    let kt = library_class_name("p.Kt").unwrap();
    assert!(!kt.facade);
    assert_eq!(kt.simple, "Kt");
    let foo_kt = library_class_name("p.FooKt").unwrap();
    assert!(foo_kt.facade);
    let nested = library_class_name("p.Outer$Inner").unwrap();
    assert_eq!(nested.fqn, "p.Outer.Inner");
    assert_eq!(nested.simple, "Inner");
    assert_eq!(nested.package, "p");
    let root = library_class_name("TopLevel").unwrap();
    assert_eq!(root.package, "");
    assert_eq!(root.fqn, "TopLevel");

    // 3. `LibrarySymbolKind::is_type` for all 10 variants.
    for kind in [
        LibrarySymbolKind::Class,
        LibrarySymbolKind::Interface,
        LibrarySymbolKind::Enum,
        LibrarySymbolKind::Record,
        LibrarySymbolKind::Annotation,
        LibrarySymbolKind::Object,
    ] {
        assert!(kind.is_type(), "{kind:?} must be a type");
    }
    for kind in [
        LibrarySymbolKind::Method,
        LibrarySymbolKind::Field,
        LibrarySymbolKind::Property,
        LibrarySymbolKind::EnumConstant,
    ] {
        assert!(!kind.is_type(), "{kind:?} must not be a type");
    }

    // 4. `LibrarySymbolIndex::default().verified()` succeeds (valid empty FST),
    //    and `verified()` rejects an index with intact FST but broken callables.
    let empty = LibrarySymbolIndex::default();
    assert!(empty.is_empty());
    assert!(empty.clone().verified().is_some());
    assert_eq!(
        empty.search(fst::automaton::Subsequence::new("")).count(),
        0
    );

    let bad_callables: LibraryCallables = serde_json::from_value(serde_json::json!({
        "facades": [],
        "receivers": [],
        "entries": [{
            "name": "x",
            "facade": 0,
            "kind": "Function",
            "index": 0,
            "receiver": null,
            "internal": false
        }],
        "extensions": []
    }))
    .unwrap();
    assert!(!bad_callables.is_intact());
    let bad_index = LibrarySymbolIndex::from_parts(Vec::new(), bad_callables);
    assert!(bad_index.verified().is_none());

    // 5. `CallablesBuilder` + `in_packages` + `without_receiver` + suspend & type-param receivers.
    let mut suspend_fn = KotlinType::class("kotlin.Function2");
    suspend_fn.suspend = true;
    let mut type_param_recv = KotlinType::class("kotlin.Any");
    type_param_recv.classifier = KotlinClassifier::TypeParameter {
        id: 0,
        name: SmolStr::new("T"),
    };

    let make_fn =
        |name: &str, visibility: KotlinVisibility, receiver: Option<KotlinType>| MemberStub {
            name: name.into(),
            kind: MemberKind::Method {
                is_static: true,
                is_default: false,
                is_vararg: false,
            },
            kotlin_info: Some(KotlinMemberInfo::Function(Box::new(KotlinFunction {
                name: name.into(),
                visibility,
                modality: KotlinModality::Final,
                member_kind: KotlinMemberKind::Declaration,
                modifiers: KotlinModifiers::default(),
                type_parameters: Vec::new(),
                receiver,
                context_receivers: Vec::new(),
                context_parameters: Vec::new(),
                value_parameters: Vec::new(),
                return_type: KotlinType::class("kotlin.Unit"),
                contract: None,
                jvm_signature: None,
                annotations: Vec::new(),
                hidden_api_since: None,
            }))),
            ..MemberStub::default()
        };
    let make_prop =
        |name: &str, visibility: KotlinVisibility, receiver: Option<KotlinType>| MemberStub {
            name: name.into(),
            kind: MemberKind::Property {
                is_static: true,
                is_var: false,
                is_const: false,
                is_lateinit: false,
                getter: None,
                setter: None,
                backing_field: None,
            },
            kotlin_info: Some(KotlinMemberInfo::Property(Box::new(KotlinProperty {
                name: name.into(),
                visibility,
                modality: KotlinModality::Final,
                member_kind: KotlinMemberKind::Declaration,
                modifiers: KotlinModifiers::default(),
                type_parameters: Vec::new(),
                receiver,
                context_receivers: Vec::new(),
                context_parameters: Vec::new(),
                return_type: KotlinType::class("kotlin.Int"),
                getter: None,
                getter_contract: None,
                setter: None,
                setter_parameter: None,
                jvm: JvmPropertySignature::default(),
                annotations: Vec::new(),
                hidden_api_since: None,
            }))),
            ..MemberStub::default()
        };

    let mut facade_a = ClassStub::new("pkg.a.AKt".into());
    facade_a.members = vec![
        make_fn("plainFn", KotlinVisibility::Public, None),
        make_fn("internalFn", KotlinVisibility::Internal, None),
        make_fn("privateFn", KotlinVisibility::Private, None),
        make_fn("protectedFn", KotlinVisibility::Protected, None),
        make_fn("suspendExt", KotlinVisibility::Public, Some(suspend_fn)),
        make_prop(
            "genericExt",
            KotlinVisibility::Public,
            Some(type_param_recv),
        ),
    ];
    facade_a.kotlin_info = Some(KotlinClassInfo {
        is_file_facade: true,
        type_aliases: vec![
            KotlinTypeAlias {
                name: "MyAlias".into(),
                visibility: KotlinVisibility::Public,
                type_parameters: Vec::new(),
                underlying_type: Some(KotlinType::class("kotlin.String")),
                expanded_type: Some(KotlinType::class("kotlin.String")),
                annotations: Vec::new(),
                hidden_api_since: None,
            },
            KotlinTypeAlias {
                name: "HiddenAlias".into(),
                visibility: KotlinVisibility::Private,
                type_parameters: Vec::new(),
                underlying_type: Some(KotlinType::class("kotlin.Int")),
                expanded_type: Some(KotlinType::class("kotlin.Int")),
                annotations: Vec::new(),
                hidden_api_since: None,
            },
        ],
        ..Default::default()
    });

    let mut facade_b = ClassStub::new("pkg.b.BKt".into());
    facade_b.members = vec![make_prop("otherPkgProp", KotlinVisibility::Public, None)];
    facade_b.kotlin_info = Some(KotlinClassInfo {
        is_file_facade: true,
        ..Default::default()
    });

    // Non-canonical `kotlin.Function02` and `kotlin.Function+2` with `suspend: true`
    // must NOT be normalized to `kotlin.coroutines.SuspendFunction1`.
    let mut bogus_leading_zero = KotlinType::class("kotlin.Function02");
    bogus_leading_zero.suspend = true;
    let mut bogus_plus = KotlinType::class("kotlin.Function+2");
    bogus_plus.suspend = true;
    let mut facade_bogus = ClassStub::new("pkg.c.CKt".into());
    facade_bogus.members = vec![
        make_fn(
            "bogusZeroExt",
            KotlinVisibility::Public,
            Some(bogus_leading_zero),
        ),
        make_fn("bogusPlusExt", KotlinVisibility::Public, Some(bogus_plus)),
    ];
    facade_bogus.kotlin_info = Some(KotlinClassInfo {
        is_file_facade: true,
        ..Default::default()
    });

    let mut builder = CallablesBuilder::default();
    builder.add("pkg.a.AKt", &facade_a);
    builder.add("pkg.b.BKt", &facade_b);
    builder.add("pkg.c.CKt", &facade_bogus);
    let callables = builder.finish();
    assert!(callables.is_intact());

    // `in_packages` filters by package.
    let pkg_b_names: Vec<_> = callables
        .in_packages(|p| p == "pkg.b")
        .map(|c| c.name)
        .collect();
    assert_eq!(pkg_b_names, ["otherPkgProp"]);

    // `without_receiver` excludes extensions and respects predicate.
    let non_ext: Vec<_> = callables
        .without_receiver(|name| name.contains("Fn") || name == "MyAlias")
        .map(|c| (c.name, c.kind, c.internal))
        .collect();
    assert_eq!(
        non_ext,
        [
            ("MyAlias", LibraryCallableKind::TypeAlias, false),
            ("internalFn", LibraryCallableKind::Function, true),
            ("plainFn", LibraryCallableKind::Function, false),
        ]
    );

    // Suspend function receiver maps to `kotlin.coroutines.SuspendFunction1` (arity - 1).
    let suspend_exts: Vec<_> = callables
        .extensions_on("kotlin.coroutines.SuspendFunction1", None)
        .map(|c| c.name)
        .collect();
    assert_eq!(suspend_exts, ["suspendExt"]);

    // Type-parameter receiver maps to `ANY_RECEIVER`.
    let any_exts: Vec<_> = callables
        .extensions_on(ANY_RECEIVER, None)
        .map(|c| c.name)
        .collect();
    assert_eq!(any_exts, ["genericExt"]);

    // Private/protected declarations never enter the table.
    assert_eq!(callables.named("privateFn").count(), 0);
    assert_eq!(callables.named("protectedFn").count(), 0);
    assert_eq!(callables.named("HiddenAlias").count(), 0);

    // `LibrarySymbolEntry::qualified_name` with empty container returns bare name.
    let root_entry = LibrarySymbolEntry {
        name: "Root".into(),
        container: "".into(),
        kind: LibrarySymbolKind::Class,
    };
    assert_eq!(root_entry.qualified_name(), "Root");
}

#[test]
fn symbol_cache_references_kotlin_presence_and_verification() {
    let lease = open_stub_cache().expect("shared stub cache opens");
    let hash = [0xABu8; 16];

    // Empty publishers slice is a no-op.
    write_archive_values_with_leases(&[], Vec::new()).unwrap();
    write_class_stubs_with_leases(&[], Vec::new()).unwrap();
    write_archive_indexes_with_leases(&[], Vec::new()).unwrap();

    // Round-trip ClassReferences and KotlinClasses through `symbol_cache`.
    let mut collector = vlie_class_file::class_references::Collector::default();
    collector.class_file(b"\0\0\0\0\0\0\0\0\0\x03\x01\0\x03p/R\x07\0\x01");
    let refs = Arc::new(collector.finish());
    let ref_val = ArchiveValue::References(Arc::clone(&refs));
    let kt_val = ArchiveValue::KotlinClasses(true);
    let sym_val = ArchiveValue::Symbols(Arc::new(LibrarySymbolIndex::default()));

    let entries = [
        ArchiveEntry {
            location: None,
            hash,
            release: Some(21),
            source_set: Some("jvmMain"),
            value: &ref_val,
        },
        ArchiveEntry {
            location: None,
            hash,
            release: Some(21),
            source_set: Some("jvmMain"),
            value: &kt_val,
        },
        ArchiveEntry {
            location: None,
            hash,
            release: Some(21),
            source_set: Some("jvmMain"),
            value: &sym_val,
        },
    ];
    write_archive_values_with_leases(&entries, vec![lease.publisher().unwrap()]).unwrap();

    let got_refs = read_archive_references(&hash, Some(21), Some("jvmMain")).unwrap();
    assert!(got_refs.may_name(vlie_class_file::top_level_class_key("p/R")));
    assert!(read_archive_references(&hash, Some(17), Some("jvmMain")).is_none());
    assert_eq!(
        read_kotlin_classes(&hash, Some(21), Some("jvmMain")),
        Some(true)
    );
    assert_eq!(read_kotlin_classes(&hash, None, None), None);
    assert!(
        read_archive_symbols(&hash, Some(21), Some("jvmMain")).is_some_and(|idx| idx.is_empty())
    );
}

#[test]
fn queries_cover_merged_index_reader_traversal_memo_capacity_and_zero_hash() {
    let tmp = TempDir::new().unwrap();
    let class_a = minimal_class("pkg/Alpha");
    let class_b = minimal_class("pkg/Beta");
    let class_sub = minimal_class("pkg/sub/Gamma");

    let dir_a = tmp.path().join("jar_a");
    let dir_b = tmp.path().join("jar_b");
    std::fs::create_dir_all(&dir_a).unwrap();
    std::fs::create_dir_all(&dir_b).unwrap();

    let (jar_a, hash_a) = jar_of_classes(
        &dir_a,
        &[
            ("pkg/Alpha.class", &class_a),
            ("pkg/sub/Gamma.class", &class_sub),
        ],
    );
    let (jar_b, hash_b) = jar_of_classes(
        &dir_b,
        &[("pkg/Alpha.class", &class_a), ("pkg/Beta.class", &class_b)],
    );

    let mut db = VlieDatabase::new();
    let entry_a = JarEntry::new(jar_a.clone(), hash_a);
    let entry_b = JarEntry::new(jar_b.clone(), hash_b);
    let cp = ClasspathInput::new(&db, vec![entry_a.clone(), entry_b].into());
    let merged = classpath_class_index(&db, cp);

    assert!(!merged.is_empty());
    assert_eq!(merged.len(), 3);
    assert!(merged.has_package(""));
    assert!(merged.has_package("pkg"));
    assert!(merged.has_package("pkg.sub"));
    assert!(!merged.has_package("missing"));
    assert_eq!(merged.classes_in_package("pkg"), ["Alpha", "Beta"]);
    assert!(merged.classes_in_package("missing").is_empty());
    assert_eq!(merged.copies("pkg.Alpha").count(), 2);
    assert_eq!(merged.copies("pkg.Beta").count(), 1);
    assert_eq!(merged.copies("pkg.Missing").count(), 0);
    assert_eq!(merged.location("pkg.Alpha").unwrap().jar_index, 0);
    assert_eq!(merged.location("pkg.Beta").unwrap().jar_index, 1);

    let mut all_classes: Vec<_> = merged.classes().collect();
    all_classes.sort_unstable();
    assert_eq!(all_classes, ["pkg.Alpha", "pkg.Beta", "pkg.sub.Gamma"]);
    let mut all_pkgs: Vec<_> = merged.packages().collect();
    all_pkgs.sort_unstable();
    assert_eq!(all_pkgs, ["pkg", "pkg.sub"]);

    assert!(merged.may_have_kotlin_facades("pkg"));
    assert!(
        merged
            .kotlin_facade_candidates("pkg")
            .contains(&"pkg.Alpha")
    );

    // `jar_module_name`, `jar_callable_index`, `jar_class_references`,
    // `classpath_class_references`, `has_kotlin_metadata`.
    let jar_a_id = entry_a.jar_id(&db);
    assert!(jar_module_name(&db, jar_a_id).is_some());
    assert!(jar_callable_index(&db, jar_a_id).is_none());
    assert!(!has_kotlin_metadata(&class_a));
    let refs = jar_class_references(&db, jar_a_id);
    assert!(refs.may_name(vlie_class_file::top_level_class_key("java/lang/Object")));
    assert!(!refs.may_name(vlie_class_file::top_level_class_key("pkg/Alpha")));
    let cp_refs = classpath_class_references(&db, cp);
    assert!(cp_refs.may_name(vlie_class_file::top_level_class_key("java/lang/Object")));

    // `lookup_class_stub` rejects a class file whose internal name doesn't
    // match its archive entry path (`path_names_class` check).
    let dir_bad = tmp.path().join("jar_bad");
    std::fs::create_dir_all(&dir_bad).unwrap();
    let (bad_jar, bad_hash) = jar_of_classes(
        &dir_bad,
        &[("pkg/WrongPath.class", &minimal_class("pkg/ActualName"))],
    );
    let bad_jar_id = JarEntry::new(bad_jar, bad_hash).jar_id(&db);
    assert!(
        lookup_class_stub(
            &db,
            bad_jar_id,
            InternedPath::new(&db, SmolStr::from("pkg/WrongPath.class")),
        )
        .is_none(),
        "class stub whose internal name disagrees with its entry path must be rejected"
    );

    // `ClassReader` rejects parent directory traversal (`../`).
    let class_dir = tmp.path().join("classes");
    std::fs::create_dir_all(&class_dir).unwrap();
    let mut reader = ClassReader::new(&class_dir, [0; 16]);
    assert!(matches!(
        reader.read("../escape.class"),
        Err(ReadError::Io(e)) if e.kind() == std::io::ErrorKind::InvalidInput
    ));

    // `cached_jar_symbol_index` with zero hash bypasses the single-flight process
    // memo so two concurrent unhashed builds on distinct archives neither deadlock
    // nor share each other's index.
    let idx_a = JarClassIndex::build_from_path(&jar_a, None).unwrap();
    let idx_b = JarClassIndex::build_from_path(&jar_b, None).unwrap();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let (sym_a, sym_b) = std::thread::scope(|scope| {
        let jar_a_ref = &jar_a;
        let idx_a_ref = &idx_a;
        let handle_a = scope.spawn(move || {
            let entered = std::sync::atomic::AtomicBool::new(false);
            cached_jar_symbol_index(jar_a_ref, [0; 16], None, None, idx_a_ref, &|| {
                if !entered.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    entered_tx.send(()).unwrap();
                    release_rx
                        .recv_timeout(Duration::from_secs(10))
                        .expect("zero-hash concurrent build must not block on single-flight memo");
                }
            })
        });
        entered_rx.recv().unwrap();
        let sym_b = cached_jar_symbol_index(&jar_b, [0; 16], None, None, &idx_b, &|| {});
        release_tx.send(()).unwrap();
        let sym_a = handle_a.join().unwrap();
        (sym_a, sym_b)
    });
    assert!(!Arc::ptr_eq(&sym_a, &sym_b));
    assert!(sym_a.entries().iter().any(|e| e.name == "Gamma"));
    assert!(!sym_a.entries().iter().any(|e| e.name == "Beta"));
    assert!(sym_b.entries().iter().any(|e| e.name == "Beta"));
    assert!(!sym_b.entries().iter().any(|e| e.name == "Gamma"));

    // Even a second request for the same unhashed archive builds its own
    // index, since no content identity proves that the bytes are unchanged.
    let again = cached_jar_symbol_index(&jar_a, [0; 16], None, None, &idx_a, &|| {});
    assert!(!Arc::ptr_eq(&again, &sym_a));
    assert_eq!(again.entries(), sym_a.entries());

    // `jar_class_index` and `jar_symbol_index` round-trip.
    assert!(jar_class_index(&db, jar_a_id).contains("pkg.Alpha"));
    assert!(!jar_symbol_index(&db, jar_a_id).is_empty());

    // Isolated `StubMemo` size/eviction/clear invariants (avoids racing on the
    // process-global memo when tests execute in parallel threads).
    let local_memo = StubMemo::new();
    assert_eq!(local_memo.size(), 0);
    local_memo.insert(
        [0x55; 16],
        "tmp/One.class",
        Decoded {
            stub: Arc::new(ClassStub::new("tmp.One".into())),
            stored: false,
        },
    );
    assert_eq!(local_memo.size(), 1);
    assert_eq!(local_memo.evict_cold(Duration::ZERO, Instant::now()), 1);
    assert_eq!(local_memo.size(), 0);
    local_memo.insert(
        [0x56; 16],
        "tmp/Two.class",
        Decoded {
            stub: Arc::new(ClassStub::new("tmp.Two".into())),
            stored: true,
        },
    );
    local_memo.clear();
    assert_eq!(local_memo.size(), 0);

    // Public capacity/flush smoke checks on the database and writer queue.
    set_memo_capacity(
        &mut db,
        vlie_core::MemoBudget::Pool {
            threads: 2,
            scale: 2,
        },
    );
    flush_stub_cache();

    // `cache_writer::Queue` multi-store batching + flush-with-timeout smoke check.
    let store1 = TempDir::new().unwrap();
    let store2 = TempDir::new().unwrap();
    let lease1 = open_library_store(store1.path()).unwrap();
    let lease2 = open_library_store(store2.path()).unwrap();
    let stub1 = Arc::new(ClassStub::new("s1.A".into()));
    let stub2 = Arc::new(ClassStub::new("s2.B".into()));
    assert!(cache_writer::queue(
        Some(archive_location(&jar_a)),
        [0x31; 16],
        "s1/A.class",
        Arc::clone(&stub1),
        lease1.publisher().unwrap(),
    ));
    assert!(cache_writer::queue(
        Some(archive_location(&jar_b)),
        [0x32; 16],
        "s2/B.class",
        Arc::clone(&stub2),
        lease2.publisher().unwrap(),
    ));
    cache_writer::flush(Some(Duration::from_secs(5)));
    assert_eq!(
        read_class_stub_from_cache([0x31; 16], "s1/A.class", store1.path())
            .unwrap()
            .as_ref(),
        Some(&*stub1)
    );
    assert_eq!(
        read_class_stub_from_cache([0x32; 16], "s2/B.class", store2.path())
            .unwrap()
            .as_ref(),
        Some(&*stub2)
    );

    let q = Queue::default();
    assert_eq!(q.counts(), (0, 0, 0));
}
