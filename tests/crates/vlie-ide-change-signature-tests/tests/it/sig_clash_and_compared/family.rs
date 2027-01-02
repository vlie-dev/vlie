// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Public API tests for connected override family resolution (`signature/family.rs`).

use rowan::TextSize;
use vlie_core::Language;
use vlie_ide_change_signature::refactor_signature::ChangeSignatureOptions;
use vlie_ide_change_signature::refactor_signature::family::override_family;
use vlie_ide_change_signature::refactor_signature::options::ParameterChange;
use vlie_ide_edit::code_action_api::Refusal;
use vlie_ide_symbol_queries::navigation::{symbol_at, symbol_view};
use vlie_salsa::{ClasspathInput, TestDb};

use super::{
    apply_options_in_file, assert_changes, assert_refuses_msg, existing, find_symbol,
    find_symbol_in_file, workspace,
};

#[test]
fn multi_level_class_inheritance_from_base_middle_and_leaf() {
    let src = "\
package p;
public class A {
    public int step(int x) { return x; }
}
// file: p/B.java
package p;
public class B extends A {
    @Override
    public int step(int x) { return x + 1; }
}
// file: p/C.java
package p;
public class C extends B {
    @Override
    public int step(int x) { return x + 2; }
}
// file: p/Use.java
package p;
class Use {
    int run(A a, B b, C c) { return a.step(1) + b.step(2) + c.step(3); }
}";

    let writer = workspace("p/A.java", src);
    let db = writer.test_db().db();

    let mut families = Vec::new();
    for file_index in 0..3 {
        let (file, sym) = find_symbol_in_file(&writer, file_index, "step(int x)");
        let fam = override_family(db, symbol_view(db, file), sym).expect("3-level family");
        assert_eq!(fam.len(), 3);
        assert_eq!(fam.iter().filter(|m| m.is_root).count(), 1);
        assert!(fam[0].is_root);
        assert!(!fam[1].is_root);
        assert!(!fam[2].is_root);
        assert!(
            fam.iter()
                .all(|m| !m.is_constructor && !m.is_interface_member && !m.is_abstract)
        );
        let paths: Vec<&str> = fam.iter().map(|m| m.file.path(db).as_str()).collect();
        assert_eq!(paths, vec!["p/A.java", "p/B.java", "p/C.java"]);
        families.push(fam);
    }
    assert_eq!(families[0], families[1]);
    assert_eq!(families[1], families[2]);

    // Triggering change signature on base, middle, or leaf updates all three and callers.
    let opts = ChangeSignatureOptions {
        name: Some("advance".into()),
        parameters: Some(vec![
            existing(0),
            ParameterChange::Added {
                ty: "int".into(),
                name: "delta".into(),
                default_value: "10".into(),
                is_vararg: false,
            },
        ]),
        ..Default::default()
    };
    for file_index in 0..3 {
        let res = apply_options_in_file("p/A.java", src, file_index, "step(int x)", &opts)
            .expect("change signature from any level");
        assert_eq!(
            res.matches("public int advance(int x, int delta)").count(),
            3,
            "file_index={file_index}:\n{res}"
        );
        assert!(
            res.contains("a.advance(1, 10) + b.advance(2, 10) + c.advance(3, 10)"),
            "file_index={file_index}:\n{res}"
        );
    }
}

#[test]
fn interface_abstract_class_and_concrete_class_flags_and_edits() {
    let src = "\
package p;
public interface Service {
    int exec(int a);
    default int fallback(int a) { return a; }
}
// file: p/AbstractService.java
package p;
public abstract class AbstractService implements Service {
    @Override
    public abstract int exec(int a);
}
// file: p/ConcreteService.java
package p;
public class ConcreteService extends AbstractService {
    @Override
    public int exec(int a) { return a * 2; }
}";

    let writer = workspace("p/Service.java", src);
    let db = writer.test_db().db();

    let (iface_file, exec_sym) = find_symbol_in_file(&writer, 0, "exec(int a)");
    let fam = override_family(db, symbol_view(db, iface_file), exec_sym).expect("exec family");
    assert_eq!(fam.len(), 3);

    // Deterministic path order: AbstractService, ConcreteService, Service.
    let by_path = |path: &str| fam.iter().find(|m| m.file.path(db) == path).unwrap();
    let svc = by_path("p/Service.java");
    assert!(svc.is_root && svc.is_interface_member && svc.is_abstract);
    let abs = by_path("p/AbstractService.java");
    assert!(!abs.is_root && !abs.is_interface_member && abs.is_abstract);
    let conc = by_path("p/ConcreteService.java");
    assert!(!conc.is_root && !conc.is_interface_member && !conc.is_abstract);

    // Default interface method has `is_interface_member = true`, `is_abstract = false`.
    let (_, fallback_sym) = find_symbol_in_file(&writer, 0, "fallback(int a)");
    let fallback_fam =
        override_family(db, symbol_view(db, iface_file), fallback_sym).expect("default family");
    assert_eq!(fallback_fam.len(), 1);
    assert!(fallback_fam[0].is_root);
    assert!(fallback_fam[0].is_interface_member);
    assert!(!fallback_fam[0].is_abstract);

    // Triggering change signature from the concrete leaf updates interface and abstract class.
    let opts = ChangeSignatureOptions {
        name: Some("runTask".into()),
        ..Default::default()
    };
    let res = apply_options_in_file("p/Service.java", src, 2, "exec(int a)", &opts)
        .expect("change signature from concrete leaf");
    assert!(res.contains("int runTask(int a);"), "{res}");
    assert!(res.contains("public abstract int runTask(int a);"), "{res}");
    assert!(
        res.contains("public int runTask(int a) { return a * 2; }"),
        "{res}"
    );
}

#[test]
fn multiple_interfaces_and_diamond_hierarchy() {
    // Two independent root interfaces joined by one implementing class.
    let joined_src = "\
package p;
public interface Left {
    int ping(int a);
}
// file: p/Right.java
package p;
public interface Right {
    int ping(int a);
}
// file: p/Both.java
package p;
public class Both implements Left, Right {
    @Override
    public int ping(int a) { return a; }
}";

    let writer = workspace("p/Left.java", joined_src);
    let db = writer.test_db().db();
    for file_index in 0..3 {
        let (file, sym) = find_symbol_in_file(&writer, file_index, "ping(int a)");
        let fam = override_family(db, symbol_view(db, file), sym).expect("joined family");
        assert_eq!(fam.len(), 3);
        assert_eq!(fam.iter().filter(|m| m.is_root).count(), 2);
        assert_eq!(fam.iter().filter(|m| m.is_interface_member).count(), 2);
    }

    // Renaming from `Left` updates `Left`, `Right`, and `Both`.
    assert_changes(
        "p/Left.java",
        joined_src,
        "ping(int a)",
        &[("name", "pong")],
        &["int pong(int a);", "public int pong(int a) { return a; }"],
    );

    // Classic 4-node diamond: `Top -> Left, Right -> Both` has exactly 1 root (`Top`).
    let diamond_src = "\
package p;
public interface Top {
    int ping(int a);
}
// file: p/Left.java
package p;
public interface Left extends Top {
    @Override
    int ping(int a);
}
// file: p/Right.java
package p;
public interface Right extends Top {
    @Override
    int ping(int a);
}
// file: p/Both.java
package p;
public class Both implements Left, Right {
    @Override
    public int ping(int a) { return a; }
}";
    let diamond_writer = workspace("p/Top.java", diamond_src);
    let diamond_db = diamond_writer.test_db().db();
    let (both_file, both_sym) = find_symbol_in_file(&diamond_writer, 3, "ping(int a)");
    let diamond_fam =
        override_family(diamond_db, symbol_view(diamond_db, both_file), both_sym).expect("diamond");
    assert_eq!(diamond_fam.len(), 4);
    assert_eq!(diamond_fam.iter().filter(|m| m.is_root).count(), 1);
    assert!(
        diamond_fam
            .iter()
            .any(|m| m.is_root && m.file.path(diamond_db) == "p/Top.java")
    );
}

#[test]
fn library_and_jdk_supertype_overrides_are_refused() {
    // Overriding `java.lang.Object.toString()`.
    let obj_src = "\
class Box {
    @Override
    public String toString() { return \"Box\"; }
}";
    let obj_writer = workspace("Box.java", obj_src);
    let obj_db = obj_writer.test_db().db();
    let (obj_file, obj_sym) = find_symbol(&obj_writer, "toString()");
    assert_eq!(
        override_family(obj_db, symbol_view(obj_db, obj_file), obj_sym),
        Err(Refusal::LibraryMember)
    );

    // Implementing `java.lang.Runnable.run()`.
    let run_src = "\
class Job implements Runnable {
    @Override
    public void run() {}
}";
    let run_writer = workspace("Job.java", run_src);
    let run_db = run_writer.test_db().db();
    let (run_file, run_sym) = find_symbol(&run_writer, "run()");
    assert_eq!(
        override_family(run_db, symbol_view(run_db, run_file), run_sym),
        Err(Refusal::LibraryMember)
    );

    // Implementing `java.lang.Comparable.compareTo(T)`.
    let cmp_src = "\
class Item implements Comparable<Item> {
    @Override
    public int compareTo(Item other) { return 0; }
}";
    let cmp_writer = workspace("Item.java", cmp_src);
    let cmp_db = cmp_writer.test_db().db();
    let (cmp_file, cmp_sym) = find_symbol(&cmp_writer, "compareTo(Item");
    assert_eq!(
        override_family(cmp_db, symbol_view(cmp_db, cmp_file), cmp_sym),
        Err(Refusal::LibraryMember)
    );

    // Overriding a method from a custom in-memory library JAR.
    let archives = std::sync::Arc::new(vlie_test_mocks::MemoryArchiveReader::new());
    let jar =
        archives.insert_abstract_class("/memory/engine.jar", "ext/Engine", &[("start", "(I)V")]);
    let ext_src = "\
package p;
class CustomEngine extends ext.Engine {
    @Override
    public void start(int mode) {}
}";
    let mut db = TestDb::new();
    db.db_mut().set_archive_reader(archives);
    let (file, _) = db.add_file_at("p/CustomEngine.java", ext_src, Language::Java);
    db.seal_workspace();
    let cp = ClasspathInput::new(db.db(), vec![jar].into());
    db.db_mut().set_classpath(cp);
    let off = TextSize::try_from(ext_src.find("start(int mode)").unwrap()).unwrap();
    let sym = symbol_at(db.db(), file, off).unwrap();
    assert_eq!(
        override_family(db.db(), symbol_view(db.db(), file), sym),
        Err(Refusal::LibraryMember)
    );
}

#[test]
fn anonymous_and_local_class_overrides_belong_to_family() {
    let src = "\
class Base {
    int compute(int a) { return a; }
}
class Factory {
    Base makeAnon() {
        return new Base() {
            @Override
            int compute(int a) { return a + 1; }
        };
    }
    int runLocal() {
        class Local extends Base {
            @Override
            int compute(int a) { return a + 2; }
        }
        return new Local().compute(5);
    }
}";

    let writer = workspace("Base.java", src);
    let db = writer.test_db().db();
    let (file, sym) = find_symbol(&writer, "compute(int a)");
    let fam = override_family(db, symbol_view(db, file), sym).expect("includes anon + local");
    assert_eq!(fam.len(), 3);
    assert_eq!(fam.iter().filter(|m| m.is_root).count(), 1);

    // Changing the base signature updates Base, anonymous class, local class, and call site.
    assert_changes(
        "Base.java",
        src,
        "compute(int a)",
        &[("name", "eval"), ("parameters", "#0, int bias = 0")],
        &[
            "int eval(int a, int bias) { return a; }",
            "int eval(int a, int bias) { return a + 1; }",
            "int eval(int a, int bias) { return a + 2; }",
            "return new Local().eval(5, 0);",
        ],
    );
}

#[test]
fn enum_constant_body_overrides_belong_to_family() {
    let src = "\
enum Op {
    INC {
        @Override
        int apply(int a) { return a + 1; }
    },
    DEC {
        @Override
        int apply(int a) { return a - 1; }
    };
    abstract int apply(int a);
    static int run() { return INC.apply(10) + DEC.apply(10); }
}";

    let writer = workspace("Op.java", src);
    let db = writer.test_db().db();
    let (file, abstract_sym) = find_symbol(&writer, "apply(int a);");
    let fam = override_family(db, symbol_view(db, file), abstract_sym).expect("enum family");
    assert_eq!(fam.len(), 3);
    assert_eq!(fam.iter().filter(|m| m.is_root).count(), 1);
    assert_eq!(fam.iter().filter(|m| m.is_abstract).count(), 1);

    assert_changes(
        "Op.java",
        src,
        "apply(int a);",
        &[("name", "eval"), ("parameters", "#0, int step = 1")],
        &[
            "int eval(int a, int step) { return a + 1; }",
            "int eval(int a, int step) { return a - 1; }",
            "abstract int eval(int a, int step);",
            "INC.eval(10, 1) + DEC.eval(10, 1)",
        ],
    );
}

#[test]
fn java_and_kotlin_bidirectional_override_families() {
    // Java interface -> Kotlin implementing class -> Java subclass.
    let java_to_kt = "\
package p;
public interface Greeter {
    String greet(String name);
}
// file: p/KtGreeter.kt
package p
open class KtGreeter : Greeter {
    override fun greet(name: String): String = \"hi \" + name
}
// file: p/JavaSubGreeter.java
package p;
public class JavaSubGreeter extends KtGreeter {
    @Override
    public String greet(String name) { return \"hello \" + name; }
}";

    let writer = workspace("p/Greeter.java", java_to_kt);
    let db = writer.test_db().db();
    let (file, sym) = find_symbol_in_file(&writer, 0, "greet(String name)");
    let fam = override_family(db, symbol_view(db, file), sym).expect("Java-Kotlin-Java family");
    assert_eq!(fam.len(), 3);
    assert_eq!(fam.iter().filter(|m| m.is_root).count(), 1);
    assert!(fam.iter().any(|m| m.file.path(db) == "p/KtGreeter.kt"));

    assert_changes(
        "p/Greeter.java",
        java_to_kt,
        "greet(String name)",
        &[("name", "welcome")],
        &[
            "String welcome(String name);",
            "override fun welcome(name: String): String",
            "public String welcome(String name)",
        ],
    );

    // Kotlin open base class -> Java subclass override.
    let kt_to_java = "\
package p
open class KtBase {
    open fun work(a: Int): Int = a
}
// file: p/JavaChild.java
package p;
public class JavaChild extends KtBase {
    @Override
    public int work(int a) { return a + 1; }
}";
    let kt_writer = workspace("p/KtBase.kt", kt_to_java);
    let kt_db = kt_writer.test_db().db();
    let (child_file, child_sym) = find_symbol_in_file(&kt_writer, 1, "work(int a)");
    let kt_fam =
        override_family(kt_db, symbol_view(kt_db, child_file), child_sym).expect("Kt->Java family");
    assert_eq!(kt_fam.len(), 2);
    assert!(
        kt_fam
            .iter()
            .any(|m| m.is_root && m.file.path(kt_db) == "p/KtBase.kt")
    );
    assert!(
        kt_fam
            .iter()
            .any(|m| !m.is_root && m.file.path(kt_db) == "p/JavaChild.java")
    );

    let res = apply_options_in_file(
        "p/KtBase.kt",
        kt_to_java,
        1,
        "work(int a)",
        &ChangeSignatureOptions {
            name: Some("execute".into()),
            ..Default::default()
        },
    )
    .expect("change signature on Java subclass updates Kotlin base");
    assert!(res.contains("open fun execute(a: Int): Int = a"), "{res}");
    assert!(res.contains("public int execute(int a)"), "{res}");
}

#[test]
fn non_virtual_methods_constructors_and_non_callables() {
    let src = "\
class Base {
    int field = 1;
    Base(int a) {}
    private void priv(int a) {}
    static void stat(int a) {}
    void withReceiver(Base this, int a) {}
}
class Sub extends Base {
    Sub(int a) { super(a); }
    void priv(int a) {}
    static void stat(int a) {}
}";

    let writer = workspace("Base.java", src);
    let db = writer.test_db().db();
    let file = writer.source_file(0);
    let view = symbol_view(db, file);

    // Private method forms a singleton root family.
    let (_, priv_sym) = find_symbol(&writer, "priv(int a)");
    let priv_fam = override_family(db, view, priv_sym).expect("private family");
    assert_eq!(priv_fam.len(), 1);
    assert!(priv_fam[0].is_root);

    // Static method forms a singleton root family.
    let (_, stat_sym) = find_symbol(&writer, "stat(int a)");
    let stat_fam = override_family(db, view, stat_sym).expect("static family");
    assert_eq!(stat_fam.len(), 1);
    assert!(stat_fam[0].is_root);

    // Constructor forms a singleton root family with `is_constructor = true`.
    let (_, ctor_sym) = find_symbol(&writer, "Base(int a)");
    let ctor_fam = override_family(db, view, ctor_sym).expect("ctor family");
    assert_eq!(ctor_fam.len(), 1);
    assert!(ctor_fam[0].is_constructor && ctor_fam[0].is_root);

    // Method with Java receiver parameter passes param count check.
    let (_, recv_sym) = find_symbol(&writer, "withReceiver(Base this");
    let recv_fam = override_family(db, view, recv_sym).expect("receiver param method");
    assert_eq!(recv_fam.len(), 1);

    // Field and class symbols are refused as `Refusal::NotACall`.
    let (_, field_sym) = find_symbol(&writer, "field = 1");
    assert_eq!(override_family(db, view, field_sym), Err(Refusal::NotACall));

    let (_, class_sym) = find_symbol(&writer, "Base {");
    assert_eq!(override_family(db, view, class_sym), Err(Refusal::NotACall));

    // Kotlin constructor is refused as `Refusal::NotACall`.
    let kt_ctor = "class Box(val x: Int)\n";
    let kt_writer = workspace("Box.kt", kt_ctor);
    let kt_db = kt_writer.test_db().db();
    let kt_file = kt_writer.source_file(0);
    let kt_off = TextSize::try_from(kt_ctor.find("Box(").unwrap()).unwrap();
    if let Some(sym) = symbol_at(kt_db, kt_file, kt_off) {
        assert_eq!(
            override_family(kt_db, symbol_view(kt_db, kt_file), sym),
            Err(Refusal::NotACall)
        );
    }
}

#[test]
fn member_refusals_entry_points_unknown_supertype_syntax_and_kotlin_modifiers() {
    // Entry points: `main`, `private readObject(1)`, `private writeObject(1)`.
    let entry_src = "\
class Ser {
    public static void main(String[] args) {}
    private void readObject(Object in) {}
    private void writeObject(Object out) {}
    public void readObject(int x) {}
    private void writeObject() {}
}";
    let entry_writer = workspace("Ser.java", entry_src);
    let entry_db = entry_writer.test_db().db();
    let entry_file = entry_writer.source_file(0);
    let entry_view = symbol_view(entry_db, entry_file);

    for needle in ["main(String[]", "readObject(Object", "writeObject(Object"] {
        let (_, sym) = find_symbol(&entry_writer, needle);
        assert_eq!(
            override_family(entry_db, entry_view, sym),
            Err(Refusal::EntryPoint),
            "{needle}"
        );
    }
    for needle in ["readObject(int", "writeObject()"] {
        let (_, sym) = find_symbol(&entry_writer, needle);
        assert!(
            override_family(entry_db, entry_view, sym).is_ok(),
            "{needle} should not be an entry point"
        );
    }

    // Unknown supertype refuses virtual methods but allows `private` and `static`.
    let unknown_sup = "\
class Sub extends MissingBase {
    void virt(int a) {}
    private void priv(int a) {}
    static void stat(int a) {}
}";
    let sup_writer = workspace("Sub.java", unknown_sup);
    let sup_db = sup_writer.test_db().db();
    let sup_file = sup_writer.source_file(0);
    let sup_view = symbol_view(sup_db, sup_file);

    let (_, virt_sym) = find_symbol(&sup_writer, "virt(int a)");
    assert_eq!(
        override_family(sup_db, sup_view, virt_sym),
        Err(Refusal::UnknownSupertype)
    );
    let (_, priv_sym) = find_symbol(&sup_writer, "priv(int a)");
    assert!(override_family(sup_db, sup_view, priv_sym).is_ok());
    let (_, stat_sym) = find_symbol(&sup_writer, "stat(int a)");
    assert!(override_family(sup_db, sup_view, stat_sym).is_ok());

    // Unresolved supertype type argument makes override family membership uncertain.
    let uncertain_src = "\
class Base<T> {
    void handle(T a) {}
}
class Sub extends Base<Missing> {
    void handle(String a) {}
}";
    assert_refuses_msg(
        "Base.java",
        uncertain_src,
        "handle(T a)",
        &[("name", "process")],
        "may override",
    );

    // Syntax error inside the method header is refused as `Refusal::SyntaxError`.
    let syntax_src = "\
class Broken {
    void bad(int a, ) {}
}";
    let syntax_writer = workspace("Broken.java", syntax_src);
    let syntax_db = syntax_writer.test_db().db();
    let syntax_file = syntax_writer.source_file(0);
    let syntax_off = TextSize::try_from(syntax_src.find("bad(").unwrap()).unwrap();
    if let Some(sym) = symbol_at(syntax_db, syntax_file, syntax_off) {
        assert_eq!(
            override_family(syntax_db, symbol_view(syntax_db, syntax_file), sym),
            Err(Refusal::SyntaxError)
        );
    }

    // Kotlin `operator` / `infix` overriders are refused as `Refusal::Convention`.
    let kt_op = "\
package p;
public class Base {
    public int plus(int a) { return a; }
}
// file: p/Sub.kt
package p
class Sub : Base() {
    override operator fun plus(a: Int): Int = a + 1
}";
    let op_writer = workspace("p/Base.java", kt_op);
    let op_db = op_writer.test_db().db();
    let (op_file, op_sym) = find_symbol(&op_writer, "plus(int a)");
    assert_eq!(
        override_family(op_db, symbol_view(op_db, op_file), op_sym),
        Err(Refusal::Convention)
    );

    // Kotlin overrider with `@JvmOverloads` is refused as `Refusal::DefaultValue`.
    let kt_default = "\
package p;
public class Base {
    public void run(int a) {}
}
// file: p/Sub.kt
package p
class Sub : Base() {
    @JvmOverloads
    override fun run(a: Int) {}
}";
    let def_writer = workspace("p/Base.java", kt_default);
    let def_db = def_writer.test_db().db();
    let (def_file, def_sym) = find_symbol(&def_writer, "run(int a)");
    assert_eq!(
        override_family(def_db, symbol_view(def_db, def_file), def_sym),
        Err(Refusal::DefaultValue)
    );
}
