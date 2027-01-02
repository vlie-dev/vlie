// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Cross-module property tests verifying algebraic invariants of fixture
//! splitting, module DAG ordering, header splitting/hashing, type comparison,
//! and reference pin selection.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use proptest::prelude::*;
use vlie_core::{JavaVersion, KotlinVersion, Language};
use vlie_fixtures::inferred_types::{
    SemanticShape, SemanticType, TypeNullability, TypePosition, TypeRecord, TypeRole, TypeSnapshot,
    TypeSourceRange, compare_types, fixture_type_hash,
};
use vlie_fixtures::{
    FixtureCompiler, FixtureHeaderEncoding, FixtureHeaderSplit, ReferencePins, build_modules,
    fixture_source_hash, module_path_jars, split_multi_file_fixture,
};

fn arb_record() -> impl Strategy<Value = TypeRecord> {
    (
        prop_oneof![Just("A.java"), Just("B.kt")],
        1u32..10,
        1u32..20,
        1u32..5,
        prop_oneof![
            Just(TypeRole::Expression),
            Just(TypeRole::Declaration),
            Just(TypeRole::TypeArguments),
            Just(TypeRole::Signature),
            Just(TypeRole::Expected),
        ],
        prop_oneof![
            Just("java.lang.String"),
            Just("java.lang.Object"),
            Just("kotlin.Int"),
            Just("kotlin.Unit"),
        ],
        prop_oneof![
            Just(TypeNullability::NotNull),
            Just(TypeNullability::Nullable),
            Just(TypeNullability::Unknown),
        ],
    )
        .prop_map(
            |(file, line, col, width, role, name, nullability)| TypeRecord {
                range: TypeSourceRange {
                    file: file.into(),
                    start: TypePosition { line, column: col },
                    end: TypePosition {
                        line,
                        column: col + width,
                    },
                },
                role,
                ty: SemanticType::new(
                    SemanticShape::Nominal {
                        name: name.into(),
                        arguments: Vec::new(),
                        outer: None,
                    },
                    nullability,
                ),
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn header_split_reconstructs_exact_input_bytes_for_ascii_and_utf16(
        header_lines in prop::collection::vec("[a-z]{1,8}: [a-z0-9 .-]{0,16}", 1..=5),
        body in "[a-zA-Z0-9 {};\n]{1,40}",
        mode in 0u8..5,
    ) {
        let encoding = match mode {
            0 => FixtureHeaderEncoding::Ascii,
            1 => FixtureHeaderEncoding::Utf16 { bom: &[0xFF, 0xFE], big_endian: false },
            2 => FixtureHeaderEncoding::Utf16 { bom: &[0xFE, 0xFF], big_endian: true },
            3 => FixtureHeaderEncoding::Utf16 { bom: &[], big_endian: false },
            _ => FixtureHeaderEncoding::Utf16 { bom: &[], big_endian: true },
        };
        let mut raw = encoding.bom().to_vec();
        let header_text: String = header_lines.iter().map(|h| format!("//! {h}\n")).collect();
        raw.extend_from_slice(&encoding.encode_header(&header_text));
        // Ensure body never starts with `//!` so split boundary is well-defined.
        let body_text = format!("class X {{ {body} }}\n");
        raw.extend_from_slice(&encoding.encode_header(&body_text));

        let split = FixtureHeaderSplit::parse(&raw);
        prop_assert_eq!(split.encoding, encoding);
        prop_assert_eq!(split.lines.len(), header_lines.len());

        // Concatenating BOM + raw header slices + body reproduces `raw` byte-for-byte.
        let mut rebuilt = split.encoding.bom().to_vec();
        for (_, slice) in &split.lines {
            rebuilt.extend_from_slice(slice);
        }
        rebuilt.extend_from_slice(split.body);
        prop_assert_eq!(&rebuilt, &raw);

        // Inserting a non-input `//! expect: none` header preserves `fixture_source_hash`
        // while changing `fixture_type_hash` (which includes header line count).
        let mut shifted = encoding.bom().to_vec();
        shifted.extend_from_slice(&encoding.encode_header("//! expect: none\n"));
        shifted.extend_from_slice(&encoding.encode_header(&header_text));
        shifted.extend_from_slice(&encoding.encode_header(&body_text));
        prop_assert_eq!(fixture_source_hash(&rebuilt), fixture_source_hash(&shifted));
        prop_assert_ne!(fixture_type_hash(&rebuilt), fixture_type_hash(&shifted));
    }

    #[test]
    fn build_modules_always_topologically_orders_any_dag_and_rejects_added_cycle(
        n in 2usize..=7,
        edges in prop::collection::vec((0usize..7, 0usize..7), 0..=15),
    ) {
        // Keep only strictly forward edges `dep < node` so the graph is guaranteed acyclic.
        let mut deps_by_node: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (a, b) in edges {
            let a = a % n;
            let b = b % n;
            if a < b && !deps_by_node[b].contains(&a) {
                deps_by_node[b].push(a);
            }
        }

        // Emit modules in reverse order to force non-trivial reordering.
        let mut fixture = String::new();
        for i in (0..n).rev() {
            let dep_list = deps_by_node[i]
                .iter()
                .map(|d| format!("m{d}"))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = write!(
                fixture,
                "// ===== file: M{i}.java =====\n// MODULE: m{i} -> {dep_list}\nclass M{i} {{}}\n"
            );
        }
        let files = split_multi_file_fixture(&fixture, Language::Java);
        let ordered = build_modules(&files).expect("acyclic graph must sort");
        prop_assert_eq!(ordered.len(), n);

        let mut seen = BTreeSet::new();
        for (id, deps) in &ordered {
            for dep in deps {
                prop_assert!(
                    seen.contains(dep),
                    "dependency {dep} of {id} appeared after {id} in {ordered:?}"
                );
            }
            seen.insert(*id);
        }

        // Close a cycle inside the generated graph by adding a back-edge from
        // the first ordered module to the last ordered module (and an edge from
        // the last back to the first when the generated graph had no path).
        let first = ordered[0].0.to_owned();
        let last = ordered[n - 1].0.to_owned();
        let mut cyclic_files = files;
        for f in &mut cyclic_files {
            if f.module_id.as_deref() == Some(first.as_str()) {
                f.module_deps.get_or_insert_with(Vec::new).push(last.clone());
            } else if f.module_id.as_deref() == Some(last.as_str()) {
                f.module_deps.get_or_insert_with(Vec::new).push(first.clone());
            }
        }
        prop_assert_eq!(build_modules(&cyclic_files), None);
    }

    #[test]
    fn module_path_jars_respects_all_acyclic_requires_edges(
        n in 2usize..=6,
        edges in prop::collection::vec((0usize..6, 0usize..6), 0..=12),
    ) {
        let mut reqs: Vec<Vec<usize>> = vec![Vec::new(); n];
        for (a, b) in edges {
            let a = a % n;
            let b = b % n;
            if a < b && !reqs[b].contains(&a) {
                reqs[b].push(a);
            }
        }
        let mut fixture = String::new();
        for i in (0..n).rev() {
            let mut body = format!("module j{i} {{\n");
            for dep in &reqs[i] {
                let _ = writeln!(body, "    requires j{dep};");
            }
            body.push_str("}\n");
            let _ = write!(
                fixture,
                "// ===== file: modulepath/j{i}/module-info.java =====\n{body}"
            );
        }
        let files = split_multi_file_fixture(&fixture, Language::Java);
        let ordered = module_path_jars(&files);
        prop_assert_eq!(ordered.len(), n);
        let pos: BTreeMap<&str, usize> = ordered
            .iter()
            .enumerate()
            .map(|(idx, (name, _))| (*name, idx))
            .collect();
        for (node, deps) in reqs.iter().enumerate() {
            let node_name = format!("j{node}");
            for dep in deps {
                let dep_name = format!("j{dep}");
                prop_assert!(
                    pos[dep_name.as_str()] < pos[node_name.as_str()],
                    "{dep_name} must precede {node_name} in {ordered:?}"
                );
            }
        }
    }

    #[test]
    fn compare_types_is_reflexive_and_antisymmetric_and_snapshot_new_is_idempotent(
        left in prop::collection::vec(arb_record(), 0..=12),
        right in prop::collection::vec(arb_record(), 0..=12),
    ) {
        let self_cmp = compare_types(&left, &left);
        prop_assert_eq!(self_cmp.equal, self_cmp.compared);
        prop_assert!(self_cmp.differences.is_empty());

        let fwd = compare_types(&left, &right);
        let rev = compare_types(&right, &left);
        prop_assert_eq!(fwd.compared, rev.compared);
        prop_assert_eq!(fwd.equal, rev.equal);
        prop_assert_eq!(fwd.differences.len(), rev.differences.len());
        for (f, r) in fwd.differences.iter().zip(&rev.differences) {
            prop_assert_eq!(&f.range, &r.range);
            prop_assert_eq!(f.role, r.role);
            prop_assert_eq!(&f.compiler, &r.vlie);
            prop_assert_eq!(&f.vlie, &r.compiler);
        }

        // `TypeSnapshot::new` sorts, deduplicates, and is idempotent.
        let snap1 = TypeSnapshot::new(BTreeMap::new(), "h".into(), left);
        let snap2 = TypeSnapshot::new(BTreeMap::new(), "h".into(), snap1.records.clone());
        prop_assert_eq!(snap1, snap2);
    }

    #[test]
    fn reference_pins_version_for_is_always_pinned_for_default_and_release_levels(
        java_level in 8u8..=27,
        kt_minor in 0u8..=5,
    ) {
        let toml = "\
[javac]
version = \"27.0.1.1\"
[javac.releases]
8 = \"25.0.5\"
21 = \"26.0.2.1\"
[kotlinc]
version = \"2.5.0\"
[kotlinc.releases]
\"2.0\" = \"2.4.21\"
\"2.1\" = \"2.4.22\"
";
        let pins = ReferencePins::parse(toml).unwrap();
        let jv = pins.version_for(FixtureCompiler::Javac(Some(JavaVersion(java_level))));
        prop_assert!(pins.javac.pins(jv));
        let kv = pins.version_for(FixtureCompiler::Kotlinc(Some(KotlinVersion::new(2, kt_minor))));
        prop_assert!(pins.kotlinc.pins(kv));
    }
}
