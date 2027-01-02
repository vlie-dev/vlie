// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The structured DataFrame schema hook. The source protocol keeps this
//! regression independent of external archives; the corresponding real
//! DataFrame 1.0.0-rc02 and Kandy 0.8.6 reductions were checked using the
//! Kotlin 2.4.21 DataFrame compiler plugin (issue #3159).

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use vlie_core::{FileId, Language};
use vlie_hir_queries::Expr;
use vlie_salsa::{
    ClasspathInput, Compilation, CompilationId, Db, DeclOrigin, FileCompilations, JarEntry,
    KotlincOptions, WellKnownType,
};
use vlie_test_mocks::TestDb;
use vlie_type_model::{Type, TypeArg, TypeKind};

fn configure(db: &mut TestDb, files: &[FileId], plugin: Option<&str>) {
    let mut options = KotlincOptions::default();
    if let Some(plugin) = plugin {
        options.activate_plugin(plugin);
    }
    let id = CompilationId {
        module: "schema".into(),
        name: "main".into(),
    };
    let compilation = Compilation {
        kotlinc: Some(Arc::new(options)),
        ..Default::default()
    };
    let table = FileCompilations::new(
        db.db(),
        files.iter().map(|file| (*file, id.clone())).collect(),
        BTreeMap::from([(id, compilation)]),
    );
    db.db_mut().set_file_compilations(table);
}

fn configure_classpath(fixture: &mut TestDb) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../vlie-binary-library-tests/tests/fixtures/stdlib-slice.jar");
    let hash = vlie_runtime::hash_classpath_entry_cached(&path)
        .expect("the stdlib-slice fixture archive is readable");
    let classpath = ClasspathInput::new(
        fixture.db(),
        Arc::from([JarEntry::new(path, *hash.as_bytes())]),
    );
    fixture.db_mut().set_classpath(classpath);
}

/// The ordered names and types a nominal schema carries.
fn assert_schema<'db>(db: &'db dyn Db, ty: Type<'db>, expected: &[(&str, WellKnownType)]) {
    let TypeKind::Applied { base, args, .. } = ty.kind(db) else {
        panic!("expected a schema")
    };
    let DeclOrigin::Schema { columns, .. } = base.origin_ref(db) else {
        panic!("expected generated schema")
    };
    assert_eq!(columns.len(), expected.len());
    assert_eq!(args.len(), expected.len());
    for (index, ((column, arg), (name, value))) in
        columns.iter().zip(args.iter()).zip(expected).enumerate()
    {
        assert_eq!(column.as_str(), *name);
        assert!(arg.inner().is_some_and(|ty| ty.is_bare(db, *value)));
        let index = u32::try_from(index).expect("schema column index fits in a member slot");
        let member = vlie_hir_queries::MemberId::new(*base, 2 * index);
        assert!(vlie_inference_bodies::schema_source_location(db, member).is_some());
    }
}

const DECLARATIONS: &[(&str, &str)] = &[
    (
        "Tuples.kt",
        r#"package kotlin
class Pair<out A, out B>(val first: A, val second: B)
infix fun <A, B> A.to(other: B): Pair<A, B> = Pair(this, other)"#,
    ),
    (
        "Annotations.kt",
        r#"package org.jetbrains.kotlinx.dataframe.annotations
annotation class Refine
annotation class Interpretable(val interpreter: String)
annotation class StringApiInterpretable(val interpreter: String)"#,
    ),
    (
        "Columns.kt",
        r#"package org.jetbrains.kotlinx.dataframe.columns
interface BaseColumn<out T>"#,
    ),
    (
        "DataFrame.kt",
        r#"package org.jetbrains.kotlinx.dataframe
import org.jetbrains.kotlinx.dataframe.columns.BaseColumn
interface DataColumn<out T> : BaseColumn<T>
interface ColumnsScope<out S>
interface ColumnsContainer<out S> : ColumnsScope<S>
interface DataFrame<out S> : ColumnsContainer<S>
interface DataRow<out S>"#,
    ),
    (
        "Constructors.kt",
        r#"package org.jetbrains.kotlinx.dataframe.api
import org.jetbrains.kotlinx.dataframe.*
import org.jetbrains.kotlinx.dataframe.columns.BaseColumn
@org.jetbrains.kotlinx.dataframe.annotations.Refine
@org.jetbrains.kotlinx.dataframe.annotations.Interpretable(interpreter = "DataFrameOfPairs")
@kotlin.jvm.JvmName("dataFrameOfColumns")
fun dataFrameOf(vararg pairs: Pair<String, BaseColumn<*>>): DataFrame<*> = TODO()
@org.jetbrains.kotlinx.dataframe.annotations.Refine
@org.jetbrains.kotlinx.dataframe.annotations.Interpretable(interpreter = "DataFrameOf3")
fun dataFrameOf(vararg pairs: Pair<String, List<Any?>>): DataFrame<*> = TODO()
fun <T> columnOf(vararg values: T): DataColumn<T> = TODO()
fun <T> values(vararg values: T): List<T> = TODO()
fun <S> DataFrame<S>.view(block: ColumnsScope<S>.() -> Unit) {}"#,
    ),
    (
        "GroupBy.kt",
        r#"package org.jetbrains.kotlinx.dataframe.api
import org.jetbrains.kotlinx.dataframe.*
interface GroupBy<out K, out G> {
    val keys: DataFrame<K>
    val groups: DataFrame<G>
}
@org.jetbrains.kotlinx.dataframe.annotations.Refine
@org.jetbrains.kotlinx.dataframe.annotations.Interpretable(interpreter = "DataFrameGroupBy")
fun <T> DataFrame<T>.groupBy(cols: ColumnsScope<T>.() -> DataColumn<*>): GroupBy<T, T> = TODO()
@org.jetbrains.kotlinx.dataframe.annotations.Refine
@org.jetbrains.kotlinx.dataframe.annotations.StringApiInterpretable(interpreter = "DataFrameGroupBy")
fun <T> DataFrame<T>.groupBy(vararg cols: String): GroupBy<T, T> = TODO()"#,
    ),
];

#[test]
fn dataframe_refinement_constructs_and_groups_columns() {
    let mut fixture = TestDb::new();
    let mut files: Vec<_> = DECLARATIONS
        .iter()
        .map(|(path, text)| fixture.add_file_at(path, text, Language::Kotlin).1)
        .collect();
    let uses = r#"import org.jetbrains.kotlinx.dataframe.*
import org.jetbrains.kotlinx.dataframe.api.*
fun use(key: String) {
    val frame = dataFrameOf("xs" to columnOf(1.0), "labels" to columnOf("A"))
    val grouped = frame.groupBy { labels }
    val named = frame.groupBy("labels")
    val dynamic = frame.groupBy(key)
    val listed = dataFrameOf("letters" to values("A", "B"))
    val unknown = dataFrameOf(key to columnOf("A"))
    frame.view {
        val number: DataColumn<Double> = xs
        val label: DataColumn<String> = this.labels
    }
    grouped.keys.view { val keyColumn: DataColumn<String> = labels }
    grouped.groups.view { val value: DataColumn<Double> = xs }
    listed.view { val letterColumn: DataColumn<String> = letters }
}"#;
    let (source, file) = fixture.add_kotlin(uses);
    files.push(file);
    let negative_text = r#"import org.jetbrains.kotlinx.dataframe.*
import org.jetbrains.kotlinx.dataframe.api.*
fun use() {
    val frame = dataFrameOf("labels" to columnOf("A"))
    frame.view {
        val wrong: DataColumn<Double> = labels
        missing
    }
}"#;
    let (negative, negative_file) = fixture.add_kotlin(negative_text);
    files.push(negative_file);
    fixture.seal_workspace();
    configure_classpath(&mut fixture);
    configure(&mut fixture, &files, Some("org.jetbrains.kotlin.dataframe"));
    {
        let db = fixture.db();
        assert!(vlie_inference_bodies::dataframe_enabled(db, file));
        let function = vlie_hir_queries::file_functions(db, source)[0];
        let body = vlie_hir_queries::function_body(db, function);
        let inference = vlie_inference_bodies::inference(db, function);
        assert!(
            inference.diagnostics.is_empty(),
            "{:?}",
            inference.diagnostics
        );
        let columns = [
            ("xs", WellKnownType::KotlinDouble),
            ("labels", WellKnownType::KotlinString),
        ];
        let key = [("labels", WellKnownType::KotlinString)];
        let mut constructors = 0;
        let mut groups = 0;
        for (expr, node) in body.body.exprs.iter() {
            let Expr::Call { method_name, .. } = node else {
                continue;
            };
            if !matches!(method_name.as_str(), "dataFrameOf" | "groupBy") {
                continue;
            }
            let ty = inference.expr_types.get(expr).expect("call result");
            let TypeKind::Applied { args, .. } = ty.kind(db) else {
                panic!("expected generic result")
            };
            let text = &uses[body
                .source_map
                .expr_range_at(expr, vlie_hir_queries::body_base_offset(db, function))];
            if method_name.as_str() == "dataFrameOf" {
                constructors += 1;
                if text.contains("key to") {
                    assert_eq!(args[0], TypeArg::Star);
                } else if text.contains("letters") {
                    assert_schema(
                        db,
                        args[0].inner().unwrap(),
                        &[("letters", WellKnownType::KotlinString)],
                    );
                } else {
                    assert_schema(db, args[0].inner().unwrap(), &columns);
                }
            } else {
                groups += 1;
                if text.ends_with("groupBy(key)") {
                    assert_eq!(args[0], TypeArg::Star);
                } else {
                    let key_schema = args[0].inner().unwrap();
                    assert_schema(db, key_schema, &key);
                    let TypeKind::Applied { base, .. } = key_schema.kind(db) else {
                        panic!("expected a generated key schema")
                    };
                    let member = vlie_hir_queries::MemberId::new(*base, 0);
                    let (origin_file, range) =
                        vlie_inference_bodies::schema_source_location(db, member)
                            .expect("group key retains the original column declaration");
                    assert_eq!(origin_file, file);
                    // Body source maps include trivia; navigation uses the
                    // significant range of the original expression.
                    let root = vlie_parse_queries::queries::full_cst(db, source).cst();
                    let range = vlie_parse_queries::positioning::significant_range(&root, range);
                    assert_eq!(usize::from(range.start()), uses.find("\"labels\"").unwrap());
                    assert_eq!(&uses[range], "\"labels\"");
                }
                assert_schema(db, args[1].inner().unwrap(), &columns);
            }
        }
        assert_eq!((constructors, groups), (3, 3));
        let function = vlie_hir_queries::file_functions(db, negative)[0];
        let inference = vlie_inference_bodies::inference(db, function);
        let found: Vec<_> = inference
            .diagnostics
            .iter()
            .map(|diagnostic| {
                (
                    diagnostic.code(),
                    negative_text
                        [diagnostic.range + vlie_hir_queries::body_base_offset(db, function)]
                    .trim(),
                )
            })
            .collect();
        assert_eq!(found, [("K08001", "labels"), ("K06004", "missing")]);
    }
    configure(&mut fixture, &files, None);
    let db = fixture.db();
    assert!(!vlie_inference_bodies::dataframe_enabled(db, file));
    let function = vlie_hir_queries::file_functions(db, negative)[0];
    let body = vlie_hir_queries::function_body(db, function);
    let inference = vlie_inference_bodies::inference(db, function);
    let (expr, _) = body.body.exprs.iter().find(|(_, expr)| matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "dataFrameOf")).expect("constructor");
    let ty = inference.expr_types.get(expr).expect("call result");
    assert!(
        matches!(ty.kind(db), TypeKind::Applied { args, .. } if args.as_ref() == [TypeArg::Star])
    );
    assert!(
        inference
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code() == "K06004"
                && negative_text
                    [diagnostic.range + vlie_hir_queries::body_base_offset(db, function)]
                .trim()
                    == "labels")
    );
}

#[test]
fn dataframe_schema_identity_backdates_cross_file_reader() {
    use salsa::plumbing::AsId;
    use vlie_salsa::{SourceFile, TypeId};

    const PRODUCER: &str = "import org.jetbrains.kotlinx.dataframe.api.*\nfun makeFrame() = dataFrameOf(\"labels\" to columnOf(\"A\"))";
    const READER: &str = "fun readFrame() = makeFrame()";
    fn setup(fixture: &mut TestDb, producer: &str) -> (SourceFile, SourceFile) {
        let mut files: Vec<_> = DECLARATIONS
            .iter()
            .map(|(path, text)| fixture.add_file_at(path, text, Language::Kotlin).1)
            .collect();
        let (source, file) = fixture.add_file_at("Producer.kt", producer, Language::Kotlin);
        let (reader, reader_file) = fixture.add_file_at("Reader.kt", READER, Language::Kotlin);
        files.extend([file, reader_file]);
        fixture.seal_workspace();
        configure_classpath(fixture);
        configure(fixture, &files, Some("org.jetbrains.kotlin.dataframe"));
        (source, reader)
    }
    fn schema<'db>(db: &'db dyn Db, reader: SourceFile) -> TypeId<'db> {
        let function = vlie_hir_queries::file_functions(db, reader)[0];
        let body = vlie_hir_queries::function_body(db, function);
        let inference = vlie_inference_bodies::inference(db, function);
        assert!(
            inference.diagnostics.is_empty(),
            "{:?}",
            inference.diagnostics
        );
        let (call, _) = body.body.exprs.iter().find(|(_, expr)| matches!(expr, Expr::Call { method_name, .. } if method_name.as_str() == "makeFrame")).expect("cross-file call");
        let ty = inference.expr_types.get(call).expect("call result");
        let TypeKind::Applied { args, .. } = ty.kind(db) else {
            panic!("expected DataFrame")
        };
        let schema = args[0].inner().expect("schema argument");
        let TypeKind::Applied { base, .. } = schema.kind(db) else {
            panic!("expected schema")
        };
        assert_schema(db, schema, &[("labels", WellKnownType::KotlinString)]);
        *base
    }
    let executions = Arc::new(parking_lot::Mutex::new(Vec::new()));
    let hook_executions = Arc::clone(&executions);
    let mut fixture = TestDb::with_event_hook(move |event| {
        if let salsa::EventKind::WillExecute { database_key } = event.kind {
            let query = format!("{database_key:?}");
            // These are the tracked first-stage and completing queries;
            // `inference_cyclic` itself is an untracked wrapper.
            if [
                "inference_acyclic(",
                "inference_cyclic_inner(",
                "inference_complete_inner(",
                "body_inference_with_facts(",
            ]
            .into_iter()
            .any(|name| query.starts_with(name))
            {
                hook_executions.lock().push(database_key.key_index());
            }
        }
    });
    let (producer, reader) = setup(&mut fixture, PRODUCER);
    executions.lock().clear();
    let (initial_id, initial_origin, reader_key) = {
        let db = fixture.db();
        let id = schema(db, reader);
        let function = vlie_hir_queries::file_functions(db, reader)[0];
        (id.as_id(), id.origin(db), function.as_id())
    };
    assert!(
        executions.lock().contains(&reader_key),
        "initial reader must execute"
    );
    let shifted = PRODUCER
        .replace(
            "fun makeFrame()",
            "// shift the producing body\nfun makeFrame()",
        )
        .replace(
            "= dataFrameOf",
            "= /* shift the producing call */ dataFrameOf",
        );
    fixture.set_file_text(producer, &shifted);
    executions.lock().clear();
    let after_origin = {
        let db = fixture.db();
        let id = schema(db, reader);
        assert_eq!(
            id.as_id(),
            initial_id,
            "schema type identity survives a source shift"
        );
        let (_, range) = vlie_inference_bodies::schema_source_location(
            db,
            vlie_hir_queries::MemberId::new(id, 0),
        )
        .expect("column source after edit");
        assert_eq!(&shifted[range], "\"labels\"");
        assert_eq!(
            usize::from(range.start()),
            shifted.find("\"labels\"").unwrap()
        );
        id.origin(db)
    };
    assert_eq!(after_origin, initial_origin);
    let executed = std::mem::take(&mut *executions.lock());
    assert!(
        !executed.contains(&reader_key),
        "cross-file reader should backdate: {executed:?}"
    );
    let mut fresh = TestDb::new();
    let (_, fresh_reader) = setup(&mut fresh, &shifted);
    assert_eq!(
        schema(fresh.db(), fresh_reader).origin(fresh.db()),
        after_origin
    );
}
