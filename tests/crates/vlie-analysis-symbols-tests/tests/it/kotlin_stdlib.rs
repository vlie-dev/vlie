// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Unit tests for the Kotlin standard-library callee table (`kotlin_stdlib`).

use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_analysis_symbols::callables::{CallableLookup, CallableTarget, kotlin_callables};
use vlie_analysis_symbols::kotlin_stdlib::{
    CalleeKind, Facts, StdlibCallee, callee_of, entries, lookup,
};
use vlie_binary_archives::{JarClassIndex, JarReader};
use vlie_binary_declarations::kotlin_model::{
    KotlinClassifier, KotlinConstructor, KotlinFunction, KotlinMemberInfo, KotlinProperty,
    KotlinType, KotlinTypeParameter, KotlinValueParameter, KotlinVariance,
};
use vlie_declaration_index::{TypeDecl, classpath_type_id, resolve_type_id_from, type_decl};
use vlie_declaration_types::MemberDeclKind;
use vlie_hir_queries::{DefId, DefKind, MemberId};
use vlie_salsa::{ClasspathInput, Db, Name, TestDb, TypeId};
use vlie_test_mocks::MemoryArchiveReader;

use crate::support::{
    db_with_fixture_jars, fixture_jar_bytes, single_java_sealed, single_kotlin_sealed,
};

/// Clean-room compiled `package kotlin; class Pair<out A, out B>(val first: A, val second: B)`.
#[rustfmt::skip]
const PAIR_CLASS_BYTES: &[u8] = b"\
\xCA\xFE\xBA\xBE\x00\x00\x00\x34\x00\x32\x01\x00\x0B\x6B\x6F\x74\x6C\x69\x6E\x2F\x50\x61\x69\x72\x07\x00\x01\x01\x00\x3C\x3C\x41\x3A\x4C\x6A\x61\x76\x61\x2F\x6C\x61\x6E\x67\x2F\x4F\x62\x6A\x65\x63\x74\x3B\x42\x3A\x4C\x6A\x61\x76\x61\x2F\x6C\x61\x6E\x67\x2F\
\x4F\x62\x6A\x65\x63\x74\x3B\x3E\x4C\x6A\x61\x76\x61\x2F\x6C\x61\x6E\x67\x2F\x4F\x62\x6A\x65\x63\x74\x3B\x01\x00\x10\x6A\x61\x76\x61\x2F\x6C\x61\x6E\x67\x2F\x4F\x62\x6A\x65\x63\x74\x07\x00\x04\x01\x00\x06\x3C\x69\x6E\x69\x74\x3E\x01\x00\x27\x28\x4C\x6A\x61\
\x76\x61\x2F\x6C\x61\x6E\x67\x2F\x4F\x62\x6A\x65\x63\x74\x3B\x4C\x6A\x61\x76\x61\x2F\x6C\x61\x6E\x67\x2F\x4F\x62\x6A\x65\x63\x74\x3B\x29\x56\x01\x00\x09\x28\x54\x41\x3B\x54\x42\x3B\x29\x56\x01\x00\x03\x28\x29\x56\x0C\x00\x06\x00\x09\x0A\x00\x05\x00\x0A\x01\
\x00\x05\x66\x69\x72\x73\x74\x01\x00\x12\x4C\x6A\x61\x76\x61\x2F\x6C\x61\x6E\x67\x2F\x4F\x62\x6A\x65\x63\x74\x3B\x0C\x00\x0C\x00\x0D\x09\x00\x02\x00\x0E\x01\x00\x06\x73\x65\x63\x6F\x6E\x64\x0C\x00\x10\x00\x0D\x09\x00\x02\x00\x11\x01\x00\x04\x74\x68\x69\x73\
\x01\x00\x0D\x4C\x6B\x6F\x74\x6C\x69\x6E\x2F\x50\x61\x69\x72\x3B\x01\x00\x08\x67\x65\x74\x46\x69\x72\x73\x74\x01\x00\x14\x28\x29\x4C\x6A\x61\x76\x61\x2F\x6C\x61\x6E\x67\x2F\x4F\x62\x6A\x65\x63\x74\x3B\x01\x00\x05\x28\x29\x54\x41\x3B\x01\x00\x09\x67\x65\x74\
\x53\x65\x63\x6F\x6E\x64\x01\x00\x05\x28\x29\x54\x42\x3B\x01\x00\x03\x54\x41\x3B\x01\x00\x03\x54\x42\x3B\x01\x00\x11\x4C\x6B\x6F\x74\x6C\x69\x6E\x2F\x4D\x65\x74\x61\x64\x61\x74\x61\x3B\x01\x00\x02\x6D\x76\x03\x00\x00\x00\x02\x03\x00\x00\x00\x05\x03\x00\x00\
\x00\x00\x01\x00\x01\x6B\x03\x00\x00\x00\x01\x01\x00\x02\x78\x69\x03\x00\x00\x00\x30\x01\x00\x02\x64\x31\x01\x00\x74\xC0\x80\x10\x0A\x02\x18\x02\x0A\x02\x08\x02\x0A\x02\x10\xC0\x80\x0A\x02\x08\x08\x18\xC0\x80\x2A\x06\x08\xC0\x80\x10\x01\x20\x01\x2A\x06\x08\
\x01\x10\x02\x20\x01\x32\x02\x30\x03\x42\x17\x12\x06\x10\x04\x1A\x02\x38\xC0\x80\x12\x06\x10\x05\x1A\x02\x38\x01\xC2\xA2\x06\x04\x08\x06\x10\x07\x52\x13\x10\x04\x1A\x02\x38\xC0\x80\xC2\xA2\x06\x0A\x0A\x02\x10\x0A\x1A\x04\x08\x08\x10\x09\x52\x13\x10\x05\x1A\
\x02\x38\x01\xC2\xA2\x06\x0A\x0A\x02\x10\x0A\x1A\x04\x08\x0B\x10\x09\x01\x00\x02\x64\x32\x01\x00\x01\x41\x01\x00\x01\x42\x01\x00\x00\x01\x00\x07\x50\x61\x69\x72\x2E\x6B\x74\x01\x00\x09\x53\x69\x67\x6E\x61\x74\x75\x72\x65\x01\x00\x04\x43\x6F\x64\x65\x01\x00\
\x0F\x4C\x69\x6E\x65\x4E\x75\x6D\x62\x65\x72\x54\x61\x62\x6C\x65\x01\x00\x12\x4C\x6F\x63\x61\x6C\x56\x61\x72\x69\x61\x62\x6C\x65\x54\x61\x62\x6C\x65\x01\x00\x0A\x53\x6F\x75\x72\x63\x65\x46\x69\x6C\x65\x01\x00\x19\x52\x75\x6E\x74\x69\x6D\x65\x56\x69\x73\x69\
\x62\x6C\x65\x41\x6E\x6E\x6F\x74\x61\x74\x69\x6F\x6E\x73\x00\x31\x00\x02\x00\x05\x00\x00\x00\x02\x00\x12\x00\x0C\x00\x0D\x00\x01\x00\x2C\x00\x00\x00\x02\x00\x1A\x00\x12\x00\x10\x00\x0D\x00\x01\x00\x2C\x00\x00\x00\x02\x00\x1B\x00\x03\x00\x01\x00\x06\x00\x07\
\x00\x02\x00\x2D\x00\x00\x00\x4D\x00\x02\x00\x03\x00\x00\x00\x0F\x2A\xB7\x00\x0B\x2A\x2B\xB5\x00\x0F\x2A\x2C\xB5\x00\x12\xB1\x00\x00\x00\x02\x00\x2E\x00\x00\x00\x06\x00\x01\x00\x00\x00\x02\x00\x2F\x00\x00\x00\x20\x00\x03\x00\x00\x00\x0F\x00\x13\x00\x14\x00\
\x00\x00\x00\x00\x0F\x00\x0C\x00\x0D\x00\x01\x00\x00\x00\x0F\x00\x10\x00\x0D\x00\x02\x00\x2C\x00\x00\x00\x02\x00\x08\x00\x11\x00\x15\x00\x16\x00\x02\x00\x2D\x00\x00\x00\x2F\x00\x01\x00\x01\x00\x00\x00\x05\x2A\xB4\x00\x0F\xB0\x00\x00\x00\x02\x00\x2E\x00\x00\
\x00\x06\x00\x01\x00\x00\x00\x02\x00\x2F\x00\x00\x00\x0C\x00\x01\x00\x00\x00\x05\x00\x13\x00\x14\x00\x00\x00\x2C\x00\x00\x00\x02\x00\x17\x00\x11\x00\x18\x00\x16\x00\x02\x00\x2D\x00\x00\x00\x2F\x00\x01\x00\x01\x00\x00\x00\x05\x2A\xB4\x00\x12\xB0\x00\x00\x00\
\x02\x00\x2E\x00\x00\x00\x06\x00\x01\x00\x00\x00\x02\x00\x2F\x00\x00\x00\x0C\x00\x01\x00\x00\x00\x05\x00\x13\x00\x14\x00\x00\x00\x2C\x00\x00\x00\x02\x00\x19\x00\x03\x00\x2C\x00\x00\x00\x02\x00\x03\x00\x30\x00\x00\x00\x02\x00\x2B\x00\x31\x00\x00\x00\x4F\x00\
\x01\x00\x1C\x00\x05\x00\x1D\x5B\x00\x03\x49\x00\x1E\x49\x00\x1F\x49\x00\x20\x00\x21\x49\x00\x22\x00\x23\x49\x00\x24\x00\x25\x5B\x00\x01\x73\x00\x26\x00\x27\x5B\x00\x0C\x73\x00\x14\x73\x00\x28\x73\x00\x29\x73\x00\x2A\x73\x00\x0C\x73\x00\x10\x73\x00\x06\x73\
\x00\x07\x73\x00\x15\x73\x00\x16\x73\x00\x0D\x73\x00\x18";

fn callee(kind: CalleeKind, name: &str, receiver: Option<&str>, params: &[&str]) -> StdlibCallee {
    StdlibCallee {
        kind,
        name: SmolStr::new(name),
        receiver: receiver.map(SmolStr::new),
        params: params.iter().map(|p| SmolStr::new(*p)).collect(),
    }
}

fn kt_type(classifier: KotlinClassifier) -> KotlinType {
    KotlinType {
        classifier,
        ..KotlinType::class("")
    }
}

fn kt_tp_ref(id: u32, name: &str) -> KotlinType {
    kt_type(KotlinClassifier::TypeParameter {
        id,
        name: SmolStr::new(name),
    })
}

fn kt_tp(id: u32, name: &str, upper_bounds: Vec<KotlinType>) -> KotlinTypeParameter {
    KotlinTypeParameter {
        id,
        name: SmolStr::new(name),
        variance: KotlinVariance::Invariant,
        reified: false,
        upper_bounds,
        annotations: Vec::new(),
    }
}

fn kt_param(name: &str, ty: KotlinType) -> KotlinValueParameter {
    KotlinValueParameter {
        name: SmolStr::new(name),
        ty,
        vararg_element_type: None,
        declares_default: false,
        crossinline: false,
        noinline: false,
        annotations: Vec::new(),
    }
}

fn kt_fn(
    name: &str,
    type_parameters: Vec<KotlinTypeParameter>,
    receiver: Option<KotlinType>,
    value_parameters: Vec<KotlinValueParameter>,
) -> KotlinFunction {
    KotlinFunction {
        name: SmolStr::new(name),
        visibility: Default::default(),
        modality: Default::default(),
        member_kind: Default::default(),
        modifiers: Default::default(),
        type_parameters,
        receiver,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        value_parameters,
        return_type: KotlinType::class("kotlin/Unit"),
        contract: None,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn kt_prop(
    name: &str,
    type_parameters: Vec<KotlinTypeParameter>,
    receiver: Option<KotlinType>,
) -> KotlinProperty {
    KotlinProperty {
        name: SmolStr::new(name),
        visibility: Default::default(),
        modality: Default::default(),
        member_kind: Default::default(),
        modifiers: Default::default(),
        type_parameters,
        receiver,
        context_receivers: Vec::new(),
        context_parameters: Vec::new(),
        return_type: KotlinType::class("kotlin/Int"),
        getter: None,
        getter_contract: None,
        setter: None,
        setter_parameter: None,
        jvm: Default::default(),
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn kt_ctor(value_parameters: Vec<KotlinValueParameter>) -> KotlinConstructor {
    KotlinConstructor {
        visibility: Default::default(),
        is_secondary: false,
        value_parameters,
        jvm_signature: None,
        annotations: Vec::new(),
        hidden_api_since: None,
    }
}

fn assert_all_members_have_no_callee<'db>(db: &'db dyn Db, owner: TypeId<'db>) {
    for m in type_decl(db, owner).members(db).iter() {
        let mid = MemberId::new(owner, m.member_index);
        let kind = match m.kind {
            MemberDeclKind::Method { .. } => DefKind::Function(mid),
            MemberDeclKind::Property { .. } => DefKind::Property(mid),
            MemberDeclKind::Constructor { .. } => DefKind::Constructor(mid),
            _ => DefKind::Field(mid),
        };
        assert_eq!(callee_of(db, DefId::new(kind)), None);
    }
}

fn member_index_where(
    db: &dyn Db,
    decl: &TypeDecl,
    pred: impl Fn(&vlie_declaration_types::MemberDecl) -> bool,
) -> u32 {
    decl.members(db)
        .iter()
        .find(|m| pred(m))
        .expect("matching member")
        .member_index
}

// ── Preserved migrated tests ─────────────────────────────────────────────────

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
    let pred = callee(
        CalleeKind::Function,
        "kotlin.collections.first",
        Some("kotlin.collections.Iterable"),
        &["kotlin.Function1"],
    );
    assert_eq!(lookup(&plain).map(|f| f.id), Some("Iterable.first"));
    assert_eq!(
        lookup(&pred).map(|f| f.id),
        Some("Iterable.first(Function1)")
    );
}

#[test]
fn a_user_defined_function_with_a_stdlib_name_does_not_match() {
    assert_eq!(
        lookup(&callee(
            CalleeKind::Function,
            "com.example.first",
            Some("kotlin.collections.Iterable"),
            &[]
        )),
        None
    );
    assert_eq!(
        lookup(&callee(
            CalleeKind::Function,
            "app.let",
            Some("kotlin.Any"),
            &["kotlin.Function1"]
        )),
        None
    );
}

#[test]
fn a_stdlib_name_with_another_receiver_or_shape_does_not_match() {
    assert_eq!(
        lookup(&callee(
            CalleeKind::Function,
            "kotlin.collections.first",
            Some("com.example.Tree"),
            &[]
        )),
        None
    );
    assert_eq!(
        lookup(&callee(
            CalleeKind::Function,
            "kotlin.collections.first",
            Some("kotlin.collections.Iterable"),
            &["kotlin.Int"]
        )),
        None
    );
}

/// Collects sorted, deduplicated stdlib entry IDs resolved inside `top_level`
/// of `file`, together with the total number of resolved call/field/path/ctor
/// targets.
fn resolved_stdlib_ids(
    db: &dyn Db,
    file: vlie_salsa::SourceFile,
    top_level: u32,
) -> (usize, Vec<&'static str>) {
    let function = vlie_hir_queries::FunctionLoc::of_member(
        db,
        file.file_id(db),
        vlie_declaration_types::ItemLoc::top_level(top_level),
        0,
    );
    let res = vlie_inference_bodies::inference(db, function);
    let defs: Vec<DefId<'_>> = res
        .call_resolutions
        .iter()
        .chain(res.field_resolutions.iter())
        .chain(res.path_resolutions.iter())
        .map(|(_, def)| *def)
        .chain(res.constructor_resolutions().iter().map(|(_, def)| *def))
        .collect();
    let mut ids: Vec<&'static str> = defs
        .iter()
        .filter_map(|def| callee_of(db, *def))
        .filter_map(|c| lookup(&c))
        .map(|e| e.id)
        .collect();
    ids.sort_unstable();
    ids.dedup();
    (defs.len(), ids)
}

fn db_with_stdlib_slice(source: &str) -> (TestDb, vlie_salsa::SourceFile) {
    let (mut db, file) = TestDb::single_kotlin(source);
    let archives = MemoryArchiveReader::new();
    let slice_jar = archives.add_zip_bytes(
        "memory://stdlib-slice.jar",
        fixture_jar_bytes("stdlib-slice.jar"),
    );
    let pair_jar = archives.add_entries(
        "memory://stdlib-pair.jar",
        &[("kotlin/Pair.class", PAIR_CLASS_BYTES)],
    );
    db.db_mut().set_archive_reader(Arc::new(archives));
    let classpath = ClasspathInput::new(db.db(), Arc::from([slice_jar, pair_jar]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    (db, file)
}

fn stdlib_slice_declared_callees() -> FxHashSet<StdlibCallee> {
    let archive = vlie_binary_archives::jar::open_archive_bytes(Arc::from(fixture_jar_bytes(
        "stdlib-slice.jar",
    )))
    .expect("stdlib-slice archive opens");
    let index = JarClassIndex::build_from_open_archive(
        Path::new("memory://stdlib-slice.jar"),
        archive,
        None,
    )
    .expect("stdlib-slice jar indexes");
    let mut reader = JarReader::from_reader(vlie_binary_archives::jar::JarBytes::Memory(
        Cursor::new(Arc::from(fixture_jar_bytes("stdlib-slice.jar"))),
    ))
    .expect("stdlib-slice jar reader opens");

    let mut out = FxHashSet::default();
    for (fqn, entry) in index.iter() {
        let stub = if let Some(builtin) = index.builtin_stub(fqn) {
            builtin.clone()
        } else if let Ok(cls) = reader.read_class(entry.path()) {
            cls
        } else {
            continue;
        };
        let Some(info) = stub.kotlin_info.as_ref() else {
            continue;
        };
        let class = stub.fqn.replace('$', ".");
        let package = class.rsplit_once('.').map_or("", |(pkg, _)| pkg);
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
fn compiled_stdlib_slice_metadata_declares_independent_table_entries() {
    let declared = stdlib_slice_declared_callees();
    let by_id: FxHashSet<&'static str> = declared
        .iter()
        .filter_map(lookup)
        .map(|entry| entry.id)
        .collect();

    for expected in [
        "Iterable.first",
        "List.first",
        "Iterable.filter",
        "Collection.count",
        "List.last(Function1)",
        "List.size",
        "List.isEmpty",
        "Set.size",
        "Set.isEmpty",
        "Map.size",
        "Map.isEmpty",
        "Map.getOrDefault",
        "String.length",
        "let",
        "with",
        "requireNotNull(Any)",
        "requireNotNull(Any, Function0)",
    ] {
        let entry = entries()
            .iter()
            .find(|e| e.id == expected)
            .unwrap_or_else(|| panic!("table missing expected entry {expected}"));
        let key = callee(entry.kind, entry.name, entry.receiver, entry.params);
        assert!(
            declared.contains(&key),
            "compiled stdlib-slice.jar metadata did not declare {expected} ({key:?})"
        );
        assert!(by_id.contains(expected), "lookup missed {expected}");
    }

    // A misspelled or nonexistent callee must not appear in compiled binary metadata.
    assert!(!declared.contains(&callee(
        CalleeKind::Function,
        "kotlin.collections.firstt",
        Some("kotlin.collections.Iterable"),
        &[],
    )));
    assert!(!declared.contains(&callee(
        CalleeKind::Function,
        "kotlin.notARealStdlibFn",
        None,
        &[],
    )));
}

#[test]
fn a_resolved_stdlib_call_finds_its_entry() {
    let (db, file) = db_with_stdlib_slice(
        "fun f(xs: List<Int>, s: String) {\n\
             xs.first()\n\
             xs.filter { it > 0 }\n\
             xs.toList()\n\
             s.let { it }\n\
         }\n\
         fun g(iter: Iterable<Int>) {\n\
             iter.first()\n\
         }\n",
    );
    let (resolved, ids) = resolved_stdlib_ids(db.db(), file, 0);
    assert!(
        resolved >= 4,
        "expected all stdlib calls to resolve, got {resolved}"
    );
    assert_eq!(
        ids,
        ["Iterable.filter", "Iterable.toList", "List.first", "let"]
    );

    let (iter_resolved, iter_ids) = resolved_stdlib_ids(db.db(), file, 1);
    assert!(
        iter_resolved >= 1,
        "expected Iterable.first to resolve, got {iter_resolved}"
    );
    assert_eq!(iter_ids, ["Iterable.first"]);
}

#[test]
fn a_user_defined_first_extension_finds_no_entry() {
    let (db, file) = db_with_stdlib_slice(
        "fun <T> List<T>.first(): T = first()\n\
         fun <T> T.let(block: (T) -> Unit) {}\n\
         fun f(xs: List<Int>, s: String) {\n\
             xs.first()\n\
             s.let { }\n\
         }\n",
    );
    let (resolved, ids) = resolved_stdlib_ids(db.db(), file, 2);
    assert!(
        resolved >= 2,
        "both user calls must resolve, got {resolved}"
    );
    assert!(ids.is_empty(), "a user declaration matched: {ids:?}");
}

#[test]
fn members_properties_and_constructors_find_their_entries() {
    let (db, file) = db_with_stdlib_slice(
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
         }\n",
    );
    let (resolved, ids) = resolved_stdlib_ids(db.db(), file, 0);
    assert!(
        resolved >= 9,
        "expected all 9 member/property/ctor calls to resolve, got {resolved}"
    );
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
    let (db, file) = db_with_stdlib_slice(
        "fun listOverloads(xs: List<Int>) {\n\
             xs.filter { it > 0 }.count()\n\
             xs.last { it > 0 }\n\
             with(xs) { size }\n\
         }\n\
         fun iterableOverloads(iter: Iterable<Int>) {\n\
             iter.count()\n\
             iter.last { it > 0 }\n\
         }\n\
         fun requireOne(xs: List<Int>) {\n\
             requireNotNull(xs.firstOrNull())\n\
         }\n\
         fun requireTwo(xs: List<Int>) {\n\
             requireNotNull(xs.firstOrNull()) { \"empty\" }\n\
         }\n",
    );
    let (list_resolved, list_ids) = resolved_stdlib_ids(db.db(), file, 0);
    assert!(
        list_resolved >= 4,
        "expected list overload calls to resolve, got {list_resolved}"
    );
    assert_eq!(
        list_ids,
        [
            "Collection.count",
            "Iterable.filter",
            "List.last(Function1)",
            "List.size",
            "with"
        ]
    );

    let (iter_resolved, iter_ids) = resolved_stdlib_ids(db.db(), file, 1);
    assert!(
        iter_resolved >= 2,
        "expected iterable overload calls to resolve, got {iter_resolved}"
    );
    assert_eq!(iter_ids, ["Iterable.count", "Iterable.last(Function1)"]);

    let (req1_resolved, req1_ids) = resolved_stdlib_ids(db.db(), file, 2);
    assert!(
        req1_resolved >= 2,
        "expected 1-arg requireNotNull to resolve, got {req1_resolved}"
    );
    assert_eq!(req1_ids, ["List.firstOrNull", "requireNotNull(Any)"]);

    let (req2_resolved, req2_ids) = resolved_stdlib_ids(db.db(), file, 3);
    assert!(
        req2_resolved >= 2,
        "expected 2-arg requireNotNull to resolve, got {req2_resolved}"
    );
    assert_eq!(
        req2_ids,
        ["List.firstOrNull", "requireNotNull(Any, Function0)"]
    );
}

#[test]
fn cyclic_type_parameter_upper_bounds_resolve_to_any() {
    let params = vec![
        kt_tp(1, "A", vec![kt_tp_ref(2, "B")]),
        kt_tp(2, "B", vec![kt_tp_ref(1, "A")]),
    ];
    let function = kt_fn("cycle", params, Some(kt_tp_ref(1, "A")), Vec::new());
    assert_eq!(
        StdlibCallee::of_function("kotlin", &function)
            .receiver
            .as_deref(),
        Some("kotlin.Any")
    );
}

// ── Pure unit tests: StdlibCallee, Facts invariants, and lookup ──────────────

#[test]
fn of_function_property_and_constructor_normalize_classifiers_and_bounds() {
    let entry_cls = kt_type(KotlinClassifier::Class(
        "kotlin/collections/Map$Entry".into(),
    ));
    let alias_ty = kt_type(KotlinClassifier::TypeAlias(
        "kotlin/collections/ArrayList".into(),
    ));
    let unresolved = kt_type(KotlinClassifier::Unresolved);
    let f = kt_fn(
        "run",
        vec![],
        Some(entry_cls),
        vec![kt_param("a", alias_ty), kt_param("u", unresolved.clone())],
    );
    assert_eq!(
        StdlibCallee::of_function("", &f),
        callee(
            CalleeKind::Function,
            "run",
            Some("kotlin.collections.Map.Entry"),
            &["kotlin.collections.ArrayList", "kotlin.Any"],
        )
    );
    assert_eq!(
        StdlibCallee::of_function("kotlin.collections", &f).name,
        "kotlin.collections.run"
    );
    assert_eq!(
        StdlibCallee::of_function("kotlin.collections.Map.Entry", &f).name,
        "kotlin.collections.Map.Entry.run"
    );

    // Unbounded, multi-bound (first wins), multi-hop chain, unknown param id, and self-cycle.
    let type_params = vec![
        kt_tp(1, "U", vec![]),
        kt_tp(
            2,
            "M",
            vec![
                KotlinType::class("kotlin/CharSequence"),
                KotlinType::class("kotlin/Comparable"),
            ],
        ),
        kt_tp(3, "H1", vec![kt_tp_ref(4, "H2")]),
        kt_tp(4, "H2", vec![kt_tp_ref(5, "H3")]),
        kt_tp(
            5,
            "H3",
            vec![KotlinType::class("kotlin/collections/Iterable")],
        ),
        kt_tp(6, "SelfLoop", vec![kt_tp_ref(6, "SelfLoop")]),
    ];
    let probe = kt_fn(
        "probe",
        type_params,
        Some(kt_tp_ref(3, "H1")),
        vec![
            kt_param("unbounded", kt_tp_ref(1, "U")),
            kt_param("multi", kt_tp_ref(2, "M")),
            kt_param("unknown", kt_tp_ref(999, "Outer")),
            kt_param("self_cycle", kt_tp_ref(6, "SelfLoop")),
        ],
    );
    assert_eq!(
        StdlibCallee::of_function("kotlin.collections", &probe),
        callee(
            CalleeKind::Function,
            "kotlin.collections.probe",
            Some("kotlin.collections.Iterable"),
            &[
                "kotlin.Any",
                "kotlin.CharSequence",
                "kotlin.Any",
                "kotlin.Any"
            ],
        )
    );

    // of_property: member, empty container, and generic extension property.
    let c_len = StdlibCallee::of_property("kotlin.String", &kt_prop("length", vec![], None));
    assert_eq!(lookup(&c_len).map(|e| e.id), Some("String.length"));
    assert_eq!(
        StdlibCallee::of_property("", &kt_prop("rootVal", vec![], None)).name,
        "rootVal"
    );

    let list_tp = kt_tp(1, "T", vec![KotlinType::class("kotlin/collections/List")]);
    let ext_prop = kt_prop("lastIndex", vec![list_tp], Some(kt_tp_ref(1, "T")));
    let c_idx = StdlibCallee::of_property("kotlin.collections", &ext_prop);
    assert_eq!(lookup(&c_idx).map(|e| e.id), Some("List.lastIndex"));

    // of_constructor: type parameters resolve to kotlin.Any; concrete classifiers normalize.
    let pair_ctor = kt_ctor(vec![
        kt_param("first", kt_tp_ref(0, "A")),
        kt_param("second", kt_tp_ref(1, "B")),
    ]);
    assert_eq!(
        lookup(&StdlibCallee::of_constructor("kotlin.Pair", &pair_ctor)).map(|e| e.id),
        Some("Pair")
    );

    let nested_ctor = kt_ctor(vec![
        kt_param(
            "e",
            kt_type(KotlinClassifier::Class("pkg/Outer$Inner".into())),
        ),
        kt_param("u", unresolved),
    ]);
    assert_eq!(
        StdlibCallee::of_constructor("pkg.Holder", &nested_ctor),
        callee(
            CalleeKind::Constructor,
            "pkg.Holder",
            None,
            &["pkg.Outer.Inner", "kotlin.Any"]
        )
    );
}

#[test]
fn entries_facts_invariants_spot_checks_and_lookup_discrimination() {
    let table = entries();
    assert!(!table.is_empty());

    for e in table {
        assert!(!e.id.is_empty() && !e.name.is_empty());
        assert!(!e.name.contains('/') && !e.name.contains('$'), "{}", e.id);
        if let Some(r) = e.receiver {
            assert!(
                !r.is_empty() && !r.contains('/') && !r.contains('$'),
                "{}",
                e.id
            );
        }
        for p in e.params {
            assert!(
                !p.is_empty() && !p.contains('/') && !p.contains('$'),
                "{}",
                e.id
            );
        }
        if e.facts.pure {
            assert!(e.facts.must_use, "pure entry must set must_use: {}", e.id);
        }
        if e.facts.returns_receiver {
            assert!(e.facts.calls_in_place && !e.facts.pure, "{}", e.id);
        }
        if e.kind == CalleeKind::Property {
            assert!(
                e.params.is_empty() && e.facts.pure && e.facts.must_use,
                "{}",
                e.id
            );
        }
        if e.kind == CalleeKind::Constructor {
            assert!(e.receiver.is_none(), "{}", e.id);
        }
    }

    let facts_of = |id: &str| table.iter().find(|e| e.id == id).expect(id).facts;
    let pure = Facts {
        pure: true,
        returns_receiver: false,
        calls_in_place: false,
        must_use: true,
    };
    let pure_inline = Facts {
        calls_in_place: true,
        ..pure
    };
    let scope = Facts {
        pure: false,
        returns_receiver: false,
        calls_in_place: true,
        must_use: false,
    };
    let ret_recv = Facts {
        returns_receiver: true,
        ..scope
    };
    let none = Facts::default();

    for (id, expected) in [
        ("let", scope),
        ("also", ret_recv),
        ("apply", ret_recv),
        ("run", scope),
        ("run(Function0)", scope),
        ("with", scope),
        ("takeIf", pure_inline),
        ("takeUnless", pure_inline),
        ("Iterable.first", pure),
        ("Iterable.first(Function1)", pure_inline),
        ("List.first", pure),
        ("Iterable.filter", pure_inline),
        ("Iterable.map", pure_inline),
        ("Iterable.forEach", scope),
        ("Pair", pure),
        ("to", pure),
        ("String.length", pure),
        ("List.size", pure),
        ("require(Boolean)", none),
        ("require(Boolean, Function0)", scope),
        ("Result.getOrThrow", none),
    ] {
        assert_eq!(facts_of(id), expected, "{id}");
    }

    let find = |kind, name, recv, params| lookup(&callee(kind, name, recv, params)).map(|e| e.id);
    use CalleeKind::{Constructor, Function, Property};

    type LookupCase<'a> = (
        CalleeKind,
        &'a str,
        Option<&'a str>,
        &'a [&'a str],
        Option<&'a str>,
    );
    let cases: &[LookupCase<'_>] = &[
        (Constructor, "kotlin.Triple", None, &["kotlin.Any"; 3], None),
        (
            Property,
            "kotlin.String.length",
            None,
            &[],
            Some("String.length"),
        ),
        (Function, "kotlin.String.length", None, &[], None),
        (Constructor, "kotlin.String.length", None, &[], None),
        (
            Property,
            "kotlin.String.length",
            Some("kotlin.String"),
            &[],
            None,
        ),
        (
            Function,
            "kotlin.Pair",
            None,
            &["kotlin.Any", "kotlin.Any"],
            None,
        ),
        (Constructor, "kotlin.Pair", None, &["kotlin.Any"], None),
        (Constructor, "kotlin.Pair", None, &["kotlin.Any"; 3], None),
        (
            Property,
            "kotlin.collections.first",
            Some("kotlin.collections.Iterable"),
            &[],
            None,
        ),
        (
            Function,
            "kotlin.run",
            Some("kotlin.Any"),
            &["kotlin.Function1"],
            Some("run"),
        ),
        (Function, "kotlin.run", None, &["kotlin.Function1"], None),
        (
            Function,
            "kotlin.run",
            None,
            &["kotlin.Function0"],
            Some("run(Function0)"),
        ),
        (
            Function,
            "kotlin.run",
            Some("kotlin.Any"),
            &["kotlin.Function0"],
            None,
        ),
        (
            Function,
            "kotlin.text.substringAfter",
            Some("kotlin.String"),
            &["kotlin.String", "kotlin.String"],
            Some("String.substringAfter(String, String)"),
        ),
        (
            Function,
            "kotlin.text.substringAfter",
            Some("kotlin.String"),
            &["kotlin.Char", "kotlin.String"],
            Some("String.substringAfter(Char, String)"),
        ),
        (
            Function,
            "kotlin.text.substringAfter",
            Some("kotlin.String"),
            &["kotlin.String", "kotlin.Char"],
            None,
        ),
        (
            Function,
            "kotlin.collections.first",
            Some("kotlin.collections.MutableList"),
            &[],
            None,
        ),
    ];
    for &(kind, name, recv, params, expected) in cases {
        assert_eq!(find(kind, name, recv, params), expected, "{kind:?} {name}");
    }
}

// ── Hermetic callee_of tests (no JDK required) ───────────────────────────────

#[test]
fn callee_of_rejects_source_java_non_callables_and_reads_library_kotlin() {
    let kt_src =
        "package p\nclass Foo<T>(val x: Int) { fun m() { val local = 1 } }\nfun topFn() {}\n";
    let (kt_db, kt_file) = single_kotlin_sealed(kt_src);
    let kdb = kt_db.db();
    let foo = resolve_type_id_from(kdb, kt_file.file_id(kdb), "p", "Foo").unwrap();

    assert_eq!(callee_of(kdb, DefId::new(DefKind::Type(foo))), None);
    assert_eq!(
        callee_of(
            kdb,
            DefId::new(DefKind::TypeParam {
                owner: foo,
                index: 0
            })
        ),
        None
    );
    assert_eq!(
        callee_of(
            kdb,
            DefId::new(DefKind::Package(Name::new(kdb, SmolStr::new("p"))))
        ),
        None
    );
    let alias = vlie_declaration_index::TypeAliasLoc::Source {
        file: kt_file.file_id(kdb),
        item_index: 2,
    };
    assert_eq!(callee_of(kdb, DefId::new(DefKind::TypeAlias(alias))), None);

    let (body_owner, binding) = vlie_hir_queries::file_functions(kdb, kt_file)
        .into_iter()
        .find_map(|func| {
            let body = vlie_hir_queries::function_body(kdb, func);
            body.body
                .bindings
                .iter()
                .find(|(_, b)| b.name == "local")
                .map(|(id, _)| (func, id))
        })
        .expect("local binding in Foo.m");
    assert_eq!(
        callee_of(
            kdb,
            DefId::new(DefKind::Local {
                body_owner,
                binding
            })
        ),
        None
    );

    assert_all_members_have_no_callee(kdb, foo);
    let CallableTarget::Function(top_mid) =
        kotlin_callables(kdb, kt_file, CallableLookup::Name("topFn"))[0].target
    else {
        panic!("expected top-level function");
    };
    assert_eq!(callee_of(kdb, DefId::new(DefKind::Function(top_mid))), None);

    let (java_db, java_file) =
        single_java_sealed("package j;\nclass J { int f; void m() {} J() {} }\n");
    let j_tid =
        resolve_type_id_from(java_db.db(), java_file.file_id(java_db.db()), "j", "J").unwrap();
    assert_all_members_have_no_callee(java_db.db(), j_tid);

    // Library JARs via `db_with_fixture_jars` (no JDK needed).
    let (db, _) = db_with_fixture_jars("package u\n", true);
    let db_ref = db.db();
    assert_all_members_have_no_callee(
        db_ref,
        classpath_type_id(db_ref, "com.example", "Box").unwrap(),
    );

    let dp_tid = classpath_type_id(db_ref, "com.example", "DataPoint").expect("DataPoint");
    let dp_decl = type_decl(db_ref, dp_tid);
    let dp_callee = |kind: DefKind<'_>| callee_of(db_ref, DefId::new(kind));
    assert_eq!(dp_callee(DefKind::Type(dp_tid)), None);
    assert_eq!(
        dp_callee(DefKind::Function(MemberId::new(dp_tid, 9999))),
        None
    );

    let x_idx = member_index_where(db_ref, &dp_decl, |m| {
        m.name.as_str() == "x" && matches!(m.kind, MemberDeclKind::Property { .. })
    });
    let x_mid = MemberId::new(dp_tid, x_idx);
    assert_eq!(
        dp_callee(DefKind::Property(x_mid)),
        Some(callee(
            CalleeKind::Property,
            "com.example.DataPoint.x",
            None,
            &[]
        ))
    );
    assert_eq!(dp_callee(DefKind::Field(x_mid)), None);

    // Getter `getX` carries KotlinMemberInfo::PropertyPart -> None.
    let get_x = member_index_where(db_ref, &dp_decl, |m| {
        m.name.as_str() == "getX" && matches!(m.kind, MemberDeclKind::Method { .. })
    });
    assert_eq!(
        dp_callee(DefKind::Function(MemberId::new(dp_tid, get_x))),
        None
    );

    let copy_idx = member_index_where(db_ref, &dp_decl, |m| {
        m.name.as_str() == "copy" && matches!(m.kind, MemberDeclKind::Method { .. })
    });
    let copy_c = dp_callee(DefKind::Function(MemberId::new(dp_tid, copy_idx))).expect("copy");
    assert_eq!(copy_c.kind, CalleeKind::Function);
    assert_eq!(copy_c.name, "com.example.DataPoint.copy");
    assert_eq!(copy_c.receiver, None);
    assert!(copy_c.params.len() >= 3);

    let ctor_idx = member_index_where(db_ref, &dp_decl, |m| {
        matches!(m.kind, MemberDeclKind::Constructor { .. })
            && matches!(
                dp_decl.kotlin_member(m.member_index),
                Some(KotlinMemberInfo::Constructor(_))
            )
    });
    let ctor_c = dp_callee(DefKind::Constructor(MemberId::new(dp_tid, ctor_idx))).expect("ctor");
    assert_eq!(ctor_c.kind, CalleeKind::Constructor);
    assert_eq!(ctor_c.name, "com.example.DataPoint");
    assert_eq!(ctor_c.receiver, None);
    assert_eq!(ctor_c.params, copy_c.params);

    let swim_tid =
        classpath_type_id(db_ref, "com.example", "KotlinSwimmer").expect("KotlinSwimmer");
    let swim_idx = member_index_where(db_ref, &type_decl(db_ref, swim_tid), |m| {
        m.name.as_str() == "swim"
    });
    assert_eq!(
        callee_of(
            db_ref,
            DefId::new(DefKind::Function(MemberId::new(swim_tid, swim_idx)))
        ),
        Some(callee(
            CalleeKind::Function,
            "com.example.KotlinSwimmer.swim",
            None,
            &[]
        ))
    );
}

#[test]
fn callee_of_reads_file_facade_and_matches_stdlib_slice_entries_without_jdk() {
    let (mut db, file) = TestDb::single_kotlin("package u\n");
    let archives = MemoryArchiveReader::new();
    let slice_jar = archives.add_zip_bytes(
        "memory://stdlib-slice.jar",
        fixture_jar_bytes("stdlib-slice.jar"),
    );
    let callables_jar = archives.add_zip_bytes(
        "memory://kotlin-callables.jar",
        fixture_jar_bytes("kotlin-callables.jar"),
    );
    db.db_mut().set_archive_reader(Arc::new(archives));
    let classpath = ClasspathInput::new(db.db(), Arc::from([slice_jar, callables_jar]));
    db.db_mut().set_classpath(classpath);
    db.seal_workspace();
    let db_ref = db.db();

    let facade_callee = |name: &str| {
        let def = match kotlin_callables(db_ref, file, CallableLookup::Name(name))[0].target {
            CallableTarget::Function(mid) => DefKind::Function(mid),
            CallableTarget::Property(mid) => DefKind::Property(mid),
            CallableTarget::TypeAlias(_) => panic!("unexpected typealias for {name}"),
        };
        callee_of(db_ref, DefId::new(def))
    };
    for (name, kind, fqn, recv, params) in [
        (
            "launch",
            CalleeKind::Function,
            "lib.calls.launch",
            None,
            &["kotlin.Int"][..],
        ),
        (
            "shout",
            CalleeKind::Function,
            "lib.calls.shout",
            Some("kotlin.String"),
            &[][..],
        ),
        (
            "version",
            CalleeKind::Property,
            "lib.calls.version",
            None,
            &[][..],
        ),
        (
            "head",
            CalleeKind::Property,
            "lib.calls.head",
            Some("kotlin.String"),
            &[][..],
        ),
    ] {
        assert_eq!(facade_callee(name), Some(callee(kind, fqn, recv, params)));
    }

    let stdlib_ids = |name: &str| -> Vec<&'static str> {
        kotlin_callables(db_ref, file, CallableLookup::Name(name))
            .into_iter()
            .filter_map(|c| match c.target {
                CallableTarget::Function(mid) => {
                    callee_of(db_ref, DefId::new(DefKind::Function(mid)))
                }
                _ => None,
            })
            .filter_map(|c| lookup(&c))
            .map(|e| e.id)
            .collect()
    };
    assert_eq!(stdlib_ids("let"), ["let"]);
    assert!(stdlib_ids("toList").contains(&"Iterable.toList"));
}
