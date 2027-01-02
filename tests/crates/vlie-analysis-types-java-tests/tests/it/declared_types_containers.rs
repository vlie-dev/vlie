// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_analysis_types_java::declared_types::DeclaredTypeAdviceCheck;
use vlie_diagnostics::DiagnosticKind::{self, *};
use vlie_salsa::Language;

use crate::{assert_kinds, check_disabled_visitor, check_file, database, selected_text};

fn run_advice(
    enabled: &[DiagnosticKind],
    declaration: &str,
) -> (String, std::sync::Arc<[vlie_diagnostics::Diagnostic]>) {
    let source = format!("import java.util.*; {declaration}");
    let mut db = database();
    let (file, _) = db.add_java(&source);
    let found = check_file(&mut db, file, DeclaredTypeAdviceCheck, enabled);
    (source, found)
}

#[test]
fn enum_instance_methods_check_optional_parameters_and_null_container_returns() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let (source, found) = run_advice(
        &[OptionalAsFieldOrParameterType, ReturnsNullInsteadOfEmpty],
        "enum Status { ACTIVE; void configure(Optional<Status> arg) {} List<Status> tags() { return null; } }",
    );
    assert_kinds(
        &found,
        &[OptionalAsFieldOrParameterType, ReturnsNullInsteadOfEmpty],
        &source,
    );
    assert_eq!(selected_text(&source, &found[0]).trim(), "Optional<Status>");
    assert_eq!(found[1].args[0], "collection");

    // Enum overriding a source interface (including with explicit `this` receiver parameters)
    // exempts the parameter but still checks null returns.
    let (source_override, found_override) = run_advice(
        &[OptionalAsFieldOrParameterType, ReturnsNullInsteadOfEmpty],
        "interface Contract { void configure(Optional<String> arg); List<String> tags(); } enum Status implements Contract { ACTIVE; public void configure(Status this, Optional<String> arg) {} public List<String> tags(Status this) { return null; } }",
    );
    assert_kinds(
        &found_override,
        &[OptionalAsFieldOrParameterType, ReturnsNullInsteadOfEmpty],
        &source_override,
    );
    assert_eq!(
        usize::from(found_override[0].range.start()),
        source_override.find("Optional<String>").unwrap()
    );

    // Enum overriding a binary library interface (including with explicit `this` receiver parameters)
    // exempts both parameter and null return.
    let library = class_file_bytes(&ClassFileSpec {
        internal_name: "p/BinaryContract",
        access_flags: 0x0601,
        methods: &[
            ClassMemberSpec {
                name: "configure",
                descriptor: "(Ljava/util/Optional;)V",
                access_flags: 0x0401,
                ..Default::default()
            },
            ClassMemberSpec {
                name: "tags",
                descriptor: "()Ljava/util/List;",
                access_flags: 0x0401,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    let mut db = database();
    install_class_archive(
        &mut db,
        "enum-contract",
        &[("p/BinaryContract.class", &library)],
    );
    let bin_source = "import java.util.*; enum Status implements p.BinaryContract { ACTIVE; public void configure(Status this, Optional<String> arg) {} public List<String> tags(Status this) { return null; } }";
    let (file, _) = db.add_java(bin_source);
    assert!(
        check_file(
            &mut db,
            file,
            DeclaredTypeAdviceCheck,
            &[OptionalAsFieldOrParameterType, ReturnsNullInsteadOfEmpty]
        )
        .is_empty()
    );
}

#[test]
fn primitive_optionals_wildcards_and_qualified_optional_calls_follow_shape_boundaries() {
    let mut db = database();
    db.add_file_at(
        "java/util/OptionalInt.java",
        "package java.util; public final class OptionalInt {}",
        Language::Java,
    );
    db.add_file_at(
        "java/util/OptionalLong.java",
        "package java.util; public final class OptionalLong {}",
        Language::Java,
    );
    db.add_file_at(
        "java/util/OptionalDouble.java",
        "package java.util; public final class OptionalDouble {}",
        Language::Java,
    );
    db.add_file_at(
        "java/util/Set.java",
        "package java.util; public interface Set<E> extends Collection<E> {}",
        Language::Java,
    );

    let source = "import java.util.*; class C { OptionalInt a; OptionalLong b; OptionalDouble c; void m(OptionalInt p) {} Optional<OptionalInt> d; List<OptionalInt> e; Optional<? extends List<C>> wildOuter; List<? extends Optional<C>> wildList; Optional<? extends Optional<Set<C>>> nestedInsideWild; Set<Optional<C>> setElem; }";
    let (file, _) = db.add_java(source);
    let found = check_file(
        &mut db,
        file,
        DeclaredTypeAdviceCheck,
        &[
            OptionalAsFieldOrParameterType,
            OptionalOfCollection,
            NestedOptionalType,
            OptionalAsCollectionElement,
        ],
    );
    assert_kinds(
        &found,
        &[
            OptionalAsFieldOrParameterType,
            OptionalAsFieldOrParameterType,
            OptionalAsFieldOrParameterType,
            OptionalOfCollection,
            OptionalAsCollectionElement,
        ],
        source,
    );
    assert_eq!(selected_text(source, &found[3]).trim(), "Set<C>");
    assert_eq!(found[3].args[0], "collection");
    assert_eq!(found[4].args[0], "Set");

    // Qualified Optional.<...> calls vs non-Optional generic invocations.
    let calls = "class C { <T> T helper() { return null; } C self() { return this; } void calls() { java.util.Optional.<Map<C, C>>empty(); Optional.<C[]>empty(); this.<List<C>>helper(); self().<List<C>>helper(); <List<C>>helper(); } }";
    let (call_src, call_found) = run_advice(&[OptionalOfCollection], calls);
    assert_kinds(
        &call_found,
        &[OptionalOfCollection, OptionalOfCollection],
        &call_src,
    );
    assert_eq!(call_found[0].args[0], "map");
    assert_eq!(call_found[1].args[0], "array");
}

#[test]
fn colon_switches_nested_switches_lambdas_and_anonymous_classes_isolate_null_returns() {
    let source = "abstract class C { abstract List<C> bodyless(); @Override List<C> unresolvedOverride() { return null; } Map<C, C> colon(int x, int y) { return switch (x) { case 0: yield null; case 1: yield switch (y) { default -> null; }; default: { int local = switch (y) { default -> { yield 1; } }; Runnable r = () -> { return; }; Object anon = new Object() { List<C> inner(int z) { return switch (z) { default -> null; }; } }; yield null; } }; } }";
    let (full, found) = run_advice(&[ReturnsNullInsteadOfEmpty], source);
    // 3 yields from `colon`, plus 0 from `anon.inner` because `anon` has no named owner (library contract),
    // 0 from `bodyless`, and 0 from `@Override` with no supertype.
    assert_kinds(&found, &[ReturnsNullInsteadOfEmpty; 3], &full);
    assert!(found.iter().all(|d| d.args[0] == "map"));
}

#[test]
fn local_class_inheritance_distinguishes_local_base_from_binary_supertype() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let parent = class_file_bytes(&ClassFileSpec {
        internal_name: "p/LibraryBase",
        methods: &[ClassMemberSpec {
            name: "fromLibrary",
            descriptor: "()Ljava/util/List;",
            access_flags: 0x0001,
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut db = database();
    install_class_archive(
        &mut db,
        "local-hierarchy",
        &[("p/LibraryBase.class", &parent)],
    );
    let source = "import java.util.*; class Host { void f() { class BaseLocal extends p.LibraryBase { void accept(Optional<Host> x) {} List<Host> fromLocal() { return null; } } class SubLocal extends BaseLocal { void accept(Optional<Host> x) {} List<Host> fromLocal() { return null; } public List<Host> fromLibrary() { return null; } } } }";
    let (file, _) = db.add_java(source);
    let found = check_file(
        &mut db,
        file,
        DeclaredTypeAdviceCheck,
        &[OptionalAsFieldOrParameterType, ReturnsNullInsteadOfEmpty],
    );
    // BaseLocal.accept (1 J43001), BaseLocal.fromLocal (1 J43002), SubLocal.fromLocal (1 J43002).
    // SubLocal.accept is exempt (overrides BaseLocal), SubLocal.fromLibrary is exempt (overrides binary LibraryBase).
    assert_kinds(
        &found,
        &[
            OptionalAsFieldOrParameterType,
            ReturnsNullInsteadOfEmpty,
            ReturnsNullInsteadOfEmpty,
        ],
        source,
    );
}

#[test]
fn annotation_interface_constants_method_references_and_malformed_declarations_handle_static_final_advice()
 {
    assert_eq!(DeclaredTypeAdviceCheck.name(), "DeclaredTypeAdviceCheck");
    assert_eq!(DeclaredTypeAdviceCheck.codes().len(), 6);

    let mut db = database();
    let (disabled_file, _) = db.add_java("import java.util.*; class C { Optional<C> f; }");
    check_disabled_visitor(&mut db, disabled_file, &DeclaredTypeAdviceCheck);

    let (anno_src, anno_found) = run_advice(
        &[MutableStaticFinalCollection],
        "@interface Config { List<Object> ITEMS = new ArrayList<>(); }",
    );
    assert_kinds(&anno_found, &[MutableStaticFinalCollection], &anno_src);
    assert_eq!(anno_found[0].args[0], "ITEMS");

    // Method references and `this.ITEMS` mutating calls suppress J43006, while `this.ITEMS.size()` keeps it.
    let (_, escaped_ref) = run_advice(
        &[MutableStaticFinalCollection],
        "class C { static final List<C> ITEMS = new ArrayList<>(); Runnable r = ITEMS::clear; }",
    );
    assert!(escaped_ref.is_empty());

    let (qualified_read_src, qualified_read) = run_advice(
        &[MutableStaticFinalCollection],
        "class C { static final List<C> ITEMS = new ArrayList<>(); int n() { return this.ITEMS.size(); } }",
    );
    assert_kinds(
        &qualified_read,
        &[MutableStaticFinalCollection],
        &qualified_read_src,
    );

    // Malformed `var` method parameter and missing declarator name recover without panics.
    let (_, recovered) = run_advice(
        &[OptionalAsFieldOrParameterType, MutableStaticFinalCollection],
        "class C { static final List<C> = new ArrayList<>(); void bad(var x) {} }",
    );
    assert!(recovered.is_empty());
}

#[test]
fn private_and_static_methods_in_anonymous_and_enum_constant_bodies_never_override() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let lib_iface = class_file_bytes(&ClassFileSpec {
        internal_name: "lib/LibApi",
        access_flags: 0x0601,
        methods: &[
            ClassMemberSpec {
                name: "libParam",
                descriptor: "(Ljava/util/Optional;)V",
                access_flags: 0x0401,
                ..Default::default()
            },
            ClassMemberSpec {
                name: "libNull",
                descriptor: "()Ljava/util/List;",
                access_flags: 0x0401,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    let decl = concat!(
        "interface SrcApi { void srcParam(Optional<String> x); List<String> srcNull(); }\n",
        "class Host {\n",
        "    Object anon = new Object() {\n",
        "        private void privParam(Optional<String> a) {}\n",
        "        static void statParam(Optional<String> b) {}\n",
        "        private List<String> privNull() { return null; }\n",
        "        static List<String> statNull() { return null; }\n",
        "        public void plainPublicParam(Optional<String> c) {}\n",
        "        public List<String> plainPublicNull() { return null; }\n",
        "        static class SameName implements lib.LibApi {\n",
        "            public void libParam(Optional<String> x) {}\n",
        "            public List<String> libNull() { return null; }\n",
        "        }\n",
        "        void hostMethod() {\n",
        "            class SameName {\n",
        "                public void libParam(Optional<String> x) {}\n",
        "                public List<String> libNull() { return null; }\n",
        "                class InnerMember {\n",
        "                    public void libParam(Optional<String> y) {}\n",
        "                    public List<String> libNull() { return null; }\n",
        "                }\n",
        "            }\n",
        "        }\n",
        "    };\n",
        "    SrcApi anonSrc = new SrcApi() {\n",
        "        public void srcParam(Optional<String> x) {}\n",
        "        public List<String> srcNull() { return null; }\n",
        "    };\n",
        "    lib.LibApi anonLib = new lib.LibApi() {\n",
        "        public void libParam(Optional<String> x) {}\n",
        "        public List<String> libNull() { return null; }\n",
        "    };\n",
        "}\n",
        "enum Kind implements lib.LibApi {\n",
        "    ITEM {\n",
        "        private void privParam(Optional<String> a) {}\n",
        "        static void statParam(Optional<String> b) {}\n",
        "        private Map<String, String> privNull() { return null; }\n",
        "        static Map<String, String> statNull() { return null; }\n",
        "        public void plainEnumParam(Optional<String> c) {}\n",
        "        public List<String> plainEnumNull() { return null; }\n",
        "        public void enumSrcParam(Optional<String> x) {}\n",
        "        public List<String> enumSrcNull() { return null; }\n",
        "        public void libParam(Optional<String> x) {}\n",
        "        public List<String> libNull() { return null; }\n",
        "    };\n",
        "    abstract void enumSrcParam(Optional<String> x);\n",
        "    abstract List<String> enumSrcNull();\n",
        "}\n",
    );
    let source = format!("import java.util.*;\n{decl}");
    let mut db = database();
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    install_class_archive(&mut db, "lib-api", &[("lib/LibApi.class", &lib_iface)]);
    let (file, _) = db.add_java(&source);
    let found = check_file(
        &mut db,
        file,
        DeclaredTypeAdviceCheck,
        &[OptionalAsFieldOrParameterType, ReturnsNullInsteadOfEmpty],
    );
    assert_kinds(
        &found,
        &[
            // SrcApi.srcParam
            OptionalAsFieldOrParameterType,
            // anon: privParam, statParam, privNull, statNull, plainPublicParam, plainPublicNull
            OptionalAsFieldOrParameterType,
            OptionalAsFieldOrParameterType,
            ReturnsNullInsteadOfEmpty,
            ReturnsNullInsteadOfEmpty,
            OptionalAsFieldOrParameterType,
            ReturnsNullInsteadOfEmpty,
            // anon.SameName implements lib.LibApi -> both exempted
            // anon.hostMethod() local SameName + SameName.InnerMember -> all 4 reported
            OptionalAsFieldOrParameterType,
            ReturnsNullInsteadOfEmpty,
            OptionalAsFieldOrParameterType,
            ReturnsNullInsteadOfEmpty,
            // anonSrc: srcParam exempted (source override), srcNull reported (source override!)
            ReturnsNullInsteadOfEmpty,
            // anonLib: libParam & libNull both exempted (library override!)
            // Kind.ITEM: privParam, statParam, privNull, statNull, plainEnumParam, plainEnumNull, enumSrcNull (enumSrcParam exempted, libParam/libNull exempted)
            OptionalAsFieldOrParameterType,
            OptionalAsFieldOrParameterType,
            ReturnsNullInsteadOfEmpty,
            ReturnsNullInsteadOfEmpty,
            OptionalAsFieldOrParameterType,
            ReturnsNullInsteadOfEmpty,
            ReturnsNullInsteadOfEmpty,
            // Kind.enumSrcParam (abstract declaration)
            OptionalAsFieldOrParameterType,
        ],
        &source,
    );
}
