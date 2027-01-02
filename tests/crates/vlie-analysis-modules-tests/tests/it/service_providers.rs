// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rules on a service and on each implementation a `provides` names
//! (JLS 7.7.3, 7.7.4). The expected faults are those javac 25 reports for
//! the same sources.

use vlie_diagnostics::DiagnosticKind::{
    self, InvalidServiceImplementation, ProviderMethodReturnNotService,
    ServiceImplementationConstructorNotPublic, ServiceImplementationIsInner,
    ServiceImplementationNotInModule, ServiceImplementationNotPublic,
    ServiceImplementationWithoutNoArgsConstructor, ServiceIsEnum,
};

use crate::archives::{Archives, ClassFile, ModuleInfo, PUBLIC};
use crate::project::{DiagnosticProject as _, Expected, Project};

const SERVICE: (&str, &str) = ("m/p/S.java", "package p; public interface S {}");

/// Asserts the one fault of `name` in the file at `path` as an
/// implementation of `p.S`.
fn expect_fault(path: &str, source: &str, name: &str, fault: Option<DiagnosticKind>) {
    let descriptor = format!("module m {{ exports p; provides p.S with {name}; }}");
    let project = Project::new(&[("m/module-info.java", &descriptor), SERVICE, (path, source)]);
    let at = format!("with ⟦{name}⟧");
    let with_service = [name, "p.S"];
    let expected: Vec<Expected<'_>> = fault
        .into_iter()
        .map(|kind| match kind {
            InvalidServiceImplementation | ProviderMethodReturnNotService => {
                (kind, at.as_str(), &with_service[..])
            }
            _ => (kind, at.as_str(), &with_service[..1]),
        })
        .collect();
    project.expect(source, "m/module-info.java", &expected);
}

/// Asserts the fault of each class `q.I` a case declares in Java.
fn expect_faults(cases: &[(&str, Option<DiagnosticKind>)]) {
    for (class, fault) in cases {
        expect_fault("m/q/I.java", &format!("package q; {class}"), "q.I", *fault);
    }
}

#[test]
fn an_implementation_is_a_concrete_subtype_of_the_service() {
    expect_faults(&[
        ("public class I implements p.S {}", None),
        (
            "public class I extends Base {} class Base implements p.S {}",
            None,
        ),
        ("public class I {}", Some(InvalidServiceImplementation)),
        (
            "public abstract class I implements p.S {}",
            Some(InvalidServiceImplementation),
        ),
        (
            "public interface I extends p.S {}",
            Some(InvalidServiceImplementation),
        ),
        ("public @interface I {}", Some(InvalidServiceImplementation)),
    ]);
}

#[test]
fn an_implementation_has_a_public_constructor_without_parameters() {
    expect_faults(&[
        (
            "public class I implements p.S { public I() {} I(int x) {} }",
            None,
        ),
        (
            "public class I implements p.S { public I(int x) {} }",
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        (
            "public class I implements p.S { I() {} public I(int x) {} }",
            Some(ServiceImplementationConstructorNotPublic),
        ),
        (
            "public class I implements p.S { protected I() {} }",
            Some(ServiceImplementationConstructorNotPublic),
        ),
    ]);
}

/// An enum's constructor is private (JLS 8.9.2) and a record's has its
/// components (JLS 8.10.4), written or not.
#[test]
fn the_constructor_an_enum_or_record_has_by_default_counts() {
    expect_faults(&[
        (
            "public enum I implements p.S { A }",
            Some(ServiceImplementationConstructorNotPublic),
        ),
        (
            "public enum I implements p.S { A(1); I(int x) {} }",
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        ("public record I() implements p.S {}", None),
        ("public record I() implements p.S { public I {} }", None),
        (
            "public record I(int x) implements p.S {}",
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        (
            "public record I(int x) implements p.S { public I {} }",
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        (
            "public record I(int x) implements p.S { public I() { this(1); } }",
            None,
        ),
    ]);
}

#[test]
fn a_member_class_is_public_and_static() {
    for (path, source, name, fault) in [
        (
            "m/q/O.java",
            "package q; public class O { public static class I implements p.S {} }",
            "q.O.I",
            None,
        ),
        (
            "m/q/O.java",
            "package q; public class O { public class I implements p.S {} }",
            "q.O.I",
            Some(ServiceImplementationIsInner),
        ),
        (
            "m/q/O.java",
            "package q; public class O { protected static class I implements p.S {} }",
            "q.O.I",
            Some(ServiceImplementationNotPublic),
        ),
        // A member class of an interface is public and static unwritten.
        (
            "m/q/O.java",
            "package q; public interface O { class I implements p.S {} }",
            "q.O.I",
            None,
        ),
    ] {
        expect_fault(path, source, name, fault);
    }
}

/// javac checks the access first and reports one fault at the name, whatever
/// else the class breaks.
#[test]
fn a_class_that_is_not_public_has_that_fault_alone() {
    expect_faults(&[
        (
            "class I implements p.S {}",
            Some(ServiceImplementationNotPublic),
        ),
        ("class I {}", Some(ServiceImplementationNotPublic)),
        (
            "abstract class I implements p.S {}",
            Some(ServiceImplementationNotPublic),
        ),
        (
            "class I implements p.S { I(int x) {} }",
            Some(ServiceImplementationNotPublic),
        ),
        (
            "class I { public static p.S provider() { return null; } }",
            Some(ServiceImplementationNotPublic),
        ),
    ]);
}

#[test]
fn the_first_broken_rule_is_the_one_reported() {
    for (member, fault) in [
        (
            "public abstract class I implements p.S { private I() {} }",
            InvalidServiceImplementation,
        ),
        (
            "public class I implements p.S { private I() {} }",
            ServiceImplementationIsInner,
        ),
        (
            "public class I { private I() {} }",
            InvalidServiceImplementation,
        ),
    ] {
        let source = format!("package q; public class O {{ {member} }}");
        expect_fault("m/q/O.java", &source, "q.O.I", Some(fault));
    }
    expect_faults(&[(
        "public class I { public I(int x) {} }",
        Some(InvalidServiceImplementation),
    )]);
}

#[test]
fn a_provider_method_replaces_the_rules_on_the_class() {
    expect_faults(&[
        (
            "public class I { I(int x) {} public static p.S provider() { return null; } }",
            None,
        ),
        (
            "public abstract class I { public static p.S provider() { return null; } }",
            None,
        ),
        (
            "public interface I { static p.S provider() { return null; } }",
            None,
        ),
        // Not the method the service loader looks for.
        (
            "public class I { static p.S provider() { return null; } }",
            Some(InvalidServiceImplementation),
        ),
        (
            "public class I { public p.S provider() { return null; } }",
            Some(InvalidServiceImplementation),
        ),
        (
            "public class I { public static p.S provider(int x) { return null; } }",
            Some(InvalidServiceImplementation),
        ),
        (
            "public class I { public static p.S provide() { return null; } }",
            Some(InvalidServiceImplementation),
        ),
        (
            "public class I extends Base {} \
             class Base { public static p.S provider() { return null; } }",
            Some(InvalidServiceImplementation),
        ),
    ]);
}

#[test]
fn a_provider_method_returns_a_subtype_of_the_service() {
    let returning = |signature: &str, fault| {
        let source = format!(
            "package q; public class I {{ public static {signature} provider() {{ }} }} \
             class Impl implements p.S {{}}"
        );
        expect_fault("m/q/I.java", &source, "q.I", fault);
    };
    for signature in [
        "p.S",
        "Impl",
        "<T extends p.S> T",
        "<T extends Impl> T",
        "<A extends p.S, B extends A> B",
    ] {
        returning(signature, None);
    }
    for signature in [
        "I",
        "void",
        "int",
        "<T extends I> T",
        "<A extends I, B extends A> B",
    ] {
        returning(signature, Some(ProviderMethodReturnNotService));
    }
    // The missing type is that error alone, where it stands, and without a
    // JDK nothing says what an array or an unbounded variable is.
    for signature in [
        "Missing",
        "<T extends Missing> T",
        "<A extends Missing, B extends A> B",
        "p.S[]",
        "<T> T",
    ] {
        returning(signature, None);
    }
}

/// A provider's names and transitive method bounds are read in its own
/// class scope, including a member class named without its qualifier.
#[test]
fn a_provider_method_transitive_bounds_and_nested_return() {
    let bad: &[Expected<'_>] = &[(
        ProviderMethodReturnNotService,
        "with ⟦q.I⟧",
        &["q.I", "p.S"],
    )];
    let descriptor = "module m { exports p; provides p.S with q.I; }";
    for (signature, expected) in [
        ("<A extends Object, B extends A> B", bad),
        ("<A extends p.S, B extends A> B", &[][..]),
        ("Bad", bad),
        ("Good", &[][..]),
        ("<A extends Bad, B extends A> B", bad),
        ("<A extends Good, B extends A> B", &[][..]),
    ] {
        let source = format!(
            "package q; public class I {{ public static {signature} provider() {{ return null; }} static class Bad {{}} static class Good implements p.S {{}} }}"
        );
        Project::new(&[
            ("m/module-info.java", descriptor),
            SERVICE,
            ("m/q/I.java", &source),
        ])
        .with_archives(Archives::new().standard_jdk())
        .expect(signature, "m/module-info.java", expected);
    }
}

/// An array is an `Object`, a `Cloneable` and a `Serializable` (JLS 4.10.3),
/// and an unbounded type variable an `Object` (JLS 4.4).
#[test]
fn a_provider_method_may_return_an_array_for_a_supertype_of_every_array() {
    let descriptor = "module m { provides java.lang.Object with q.Ints, q.Any, q.Int; \
                      provides java.util.List with q.Ints, q.Any; \
                      exports p; provides p.S with q.Services; }";
    let provider = |class: &str, returned: &str| {
        format!("package q; public class {class} {{ public static {returned} provider() {{ }} }}")
    };
    let services = provider("Services", "p.S[]");
    let (ints, any, int) = (
        provider("Ints", "int[]"),
        provider("Any", "<T> T"),
        provider("Int", "int"),
    );
    Project::new(&[
        ("m/module-info.java", descriptor),
        ("m/q/Ints.java", &ints),
        ("m/q/Any.java", &any),
        ("m/q/Int.java", &int),
        ("m/q/Services.java", &services),
        SERVICE,
    ])
    .with_archives(Archives::new().standard_jdk())
    .expect(
        descriptor,
        "m/module-info.java",
        &[
            (
                ProviderMethodReturnNotService,
                "⟦q.Int⟧;",
                &["q.Int", "java.lang.Object"],
            ),
            (
                ProviderMethodReturnNotService,
                "List with ⟦q.Ints⟧",
                &["q.Ints", "java.util.List"],
            ),
            (
                ProviderMethodReturnNotService,
                "⟦q.Any⟧;",
                &["q.Any", "java.util.List"],
            ),
            (
                ProviderMethodReturnNotService,
                "⟦q.Services⟧",
                &["q.Services", "p.S"],
            ),
        ],
    );
}

/// The class file of a Kotlin class has the public members and the
/// constructor without parameters its source gives it on the JVM.
#[test]
fn a_kotlin_implementation_is_judged_as_its_class_file_is() {
    for (source, fault) in [
        ("package q\nclass I : p.S", None),
        ("package q\ninternal class I : p.S", None),
        ("package q\nclass I internal constructor() : p.S", None),
        (
            "package q\nclass I(val x: Int = 1, val y: Int = 2) : p.S",
            None,
        ),
        (
            "package q\nclass I(val x: Int = 1, val y: Int) : p.S",
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        (
            "package q\nclass I private constructor() : p.S",
            Some(ServiceImplementationConstructorNotPublic),
        ),
        (
            "package q\nprivate class I : p.S",
            Some(ServiceImplementationNotPublic),
        ),
        ("package q\nclass I", Some(InvalidServiceImplementation)),
        (
            "package q\nclass I private constructor() {\n  companion object {\n    \
             @JvmStatic fun provider(): p.S = TODO()\n  }\n}",
            None,
        ),
        (
            "package q\nclass I {\n  companion object {\n    \
             fun provider(): p.S = TODO()\n  }\n}",
            Some(InvalidServiceImplementation),
        ),
        (
            "package q\nclass I {\n  companion object {\n    \
             @JvmStatic fun provider() { }\n  }\n}",
            Some(ProviderMethodReturnNotService),
        ),
        // The type of the expression is not inferred here.
        (
            "package q\nclass I {\n  companion object {\n    \
             @JvmStatic fun provider() = TODO()\n  }\n}",
            None,
        ),
    ] {
        expect_fault("m/q/I.kt", source, "q.I", fault);
    }
}

/// kotlinc writes the class files these verdicts of javac are for.
#[test]
fn a_kotlin_constructor_is_the_one_its_class_file_has() {
    for (name, class, fault) in [
        ("q.I", "data class I(val x: Int = 0) : p.S", None),
        // A private constructor has no parameterless one beside it.
        (
            "q.I",
            "class I private constructor(val x: Int = 1) : p.S",
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        (
            "q.I",
            "class I : p.S { constructor(x: Int = 1) }",
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        (
            "q.I",
            "class I : p.S { @JvmOverloads constructor(x: Int = 1) }",
            None,
        ),
        (
            "q.I",
            "class I(vararg val x: Int) : p.S",
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        (
            "q.I",
            "sealed class I : p.S",
            Some(InvalidServiceImplementation),
        ),
        (
            "q.I",
            "annotation class I",
            Some(InvalidServiceImplementation),
        ),
        (
            "q.I",
            "enum class I : p.S { A }",
            Some(ServiceImplementationConstructorNotPublic),
        ),
        (
            "q.I",
            "object I : p.S",
            Some(ServiceImplementationConstructorNotPublic),
        ),
        (
            "q.O.Companion",
            "class O { companion object : p.S }",
            Some(ServiceImplementationConstructorNotPublic),
        ),
        ("q.O.I", "class O { class I : p.S }", None),
        (
            "q.O.I",
            "class O { inner class I : p.S }",
            Some(ServiceImplementationIsInner),
        ),
    ] {
        expect_fault("m/q/I.kt", &format!("package q\n{class}"), name, fault);
    }
}

/// kotlinc names and shapes the method the service loader looks for.
#[test]
fn a_kotlin_provider_method_is_the_one_its_class_file_has() {
    let uncalled = Some(InvalidServiceImplementation);
    for (method, fault) in [
        ("@JvmStatic fun provider(): p.S? = null", None),
        (
            "@JvmStatic @JvmName(\"provider\") fun make(): p.S = TODO()",
            None,
        ),
        (
            "@JvmStatic @JvmOverloads fun provider(x: Int = 1): p.S = TODO()",
            None,
        ),
        (
            "@JvmStatic fun provider(x: Int = 1): p.S = TODO()",
            uncalled,
        ),
        ("@JvmStatic suspend fun provider(): p.S = TODO()", uncalled),
        ("@JvmStatic fun Int.provider(): p.S = TODO()", uncalled),
        ("@JvmStatic val provider: p.S get() = TODO()", uncalled),
    ] {
        for class in [
            format!("class I {{ companion object {{ {method} }} }}"),
            format!("object I {{ {method} }}"),
        ] {
            expect_fault("m/q/I.kt", &format!("package q\n{class}"), "q.I", fault);
        }
    }
}

/// kotlinc writes the name of its module after that of an `internal`
/// function, unless `@PublishedApi` keeps it.
#[test]
fn an_internal_kotlin_function_is_no_provider_method() {
    let descriptor = "module m { exports p; provides p.S with q.I; }";
    let fault: &[Expected<'_>] = &[(InvalidServiceImplementation, "⟦q.I⟧", &["q.I", "p.S"])];
    for (function, expected) in [
        ("internal fun provider(): p.S", fault),
        ("@PublishedApi internal fun provider(): p.S", &[]),
        ("fun provider(): p.S", &[]),
    ] {
        let class = format!("class I {{ companion object {{ @JvmStatic {function} = TODO() }} }}");
        Project::new(&[
            ("m/module-info.java", descriptor),
            SERVICE,
            ("m/q/I.kt", &format!("package q\n{class}")),
        ])
        .kotlinc(&["-module-name", "app"])
        .expect(function, "m/module-info.java", expected);
    }
}

#[test]
fn each_implementation_of_a_directive_is_judged_at_its_own_name() {
    let descriptor = "module m { exports p; provides p.S with q.A, q.B, q.Gone, q.C; }";
    Project::new(&[
        ("m/module-info.java", descriptor),
        SERVICE,
        ("m/q/A.java", "package q; public class A {}"),
        ("m/q/B.java", "package q; public class B implements p.S {}"),
        ("m/q/C.java", "package q; class C implements p.S {}"),
    ])
    .expect(
        descriptor,
        "m/module-info.java",
        &[
            (InvalidServiceImplementation, "⟦q.A⟧", &["q.A", "p.S"]),
            (DiagnosticKind::UnresolvedTypeRef, "⟦Gone⟧", &["Gone"]),
            (ServiceImplementationNotPublic, "⟦q.C⟧", &["q.C"]),
        ],
    );
}

#[test]
fn a_used_service_is_no_enum() {
    let cases: &[(&str, &[Expected<'_>])] = &[
        ("public enum T {}", &[(ServiceIsEnum, "⟦p.T⟧", &["p.T"])]),
        ("public interface T {}", &[]),
        ("public abstract class T {}", &[]),
        ("public @interface T {}", &[]),
        ("public record T() {}", &[]),
    ];
    for (class, expected) in cases {
        Project::new(&[
            ("m/module-info.java", "module m { uses p.T; }"),
            ("m/p/T.java", &format!("package p; {class}")),
        ])
        .expect(class, "m/module-info.java", expected);
    }
}

/// javac names the module of the class and still checks the class.
#[test]
fn an_implementation_is_declared_in_the_module_that_provides_it() {
    let descriptor = "module m { exports p; provides java.lang.Runnable with \
                      java.lang.Thread, java.lang.String; provides p.S with q.I; }";
    Project::new(&[
        ("m/module-info.java", descriptor),
        SERVICE,
        ("m/q/I.java", "package q; public class I implements p.S {}"),
    ])
    .with_archives(Archives::new().standard_jdk())
    .expect(
        descriptor,
        "m/module-info.java",
        &[
            (
                ServiceImplementationNotInModule,
                "⟦provides⟧ java",
                &["java.lang.Thread"],
            ),
            (
                ServiceImplementationNotInModule,
                "⟦provides⟧ java",
                &["java.lang.String"],
            ),
            (
                InvalidServiceImplementation,
                "⟦java.lang.String⟧",
                &["java.lang.String", "java.lang.Runnable"],
            ),
        ],
    );
}

#[test]
fn a_class_of_another_source_module_is_no_implementation_and_keeps_its_faults() {
    let descriptor = "module m { requires n; exports p; provides p.S with r.I, r.J; }";
    Project::new(&[
        ("m/module-info.java", descriptor),
        ("m/p/S.java", "package p; public interface S {}"),
        ("n/module-info.java", "module n { requires m; exports r; }"),
        ("n/r/I.java", "package r; public class I implements p.S {}"),
        (
            "n/r/J.java",
            "package r; public class J implements p.S { J() {} }",
        ),
    ])
    .expect(
        descriptor,
        "m/module-info.java",
        &[
            (DiagnosticKind::CyclicRequires, "requires ⟦n⟧", &["n"]),
            (ServiceImplementationNotInModule, "⟦provides⟧", &["r.I"]),
            (ServiceImplementationNotInModule, "⟦provides⟧", &["r.J"]),
            (ServiceImplementationConstructorNotPublic, "⟦r.J⟧", &["r.J"]),
        ],
    );
}

/// The inaccessible package is the one error javac reports for the name.
#[test]
fn a_type_the_module_cannot_see_breaks_no_service_rule() {
    let lib = ModuleInfo {
        name: "lib",
        exports: &[("open", &[])],
        ..ModuleInfo::default()
    };
    let archives = Archives::new().standard_jdk().jar(
        "lib.jar",
        Some(lib),
        &[
            ClassFile::interface("open/Service"),
            ClassFile::class("hidden/Secret").methods(&[("<init>", "()V", PUBLIC)]),
        ],
    );
    let descriptor = "module m { requires lib; exports p; \
                      provides open.Service with hidden.Secret; \
                      provides hidden.Secret with q.I; }";
    Project::new(&[
        ("m/module-info.java", descriptor),
        SERVICE,
        ("m/q/I.java", "package q; public class I implements p.S {}"),
    ])
    .with_archives(archives)
    .javac(&["--module-path", "{lib}/lib.jar"])
    .expect(
        descriptor,
        "m/module-info.java",
        &[
            (
                DiagnosticKind::TypeNotVisibleAcrossModule,
                "with ⟦hidden.Secret⟧",
                &["Secret", "lib", "hidden", "m"],
            ),
            (
                DiagnosticKind::TypeNotVisibleAcrossModule,
                "provides ⟦hidden.Secret⟧",
                &["Secret", "lib", "hidden", "m"],
            ),
        ],
    );
}

/// The return of a Kotlin provider is judged by the JVM signature kotlinc
/// writes, including the distinction between primitive and boxed results.
#[test]
fn a_kotlin_provider_method_uses_jvm_return_type() {
    for (service, result, invalid) in [
        ("java.lang.Object", "Int", true),
        ("java.lang.Object", "Unit", true),
        ("java.lang.Object", "Int?", false),
        ("java.lang.Object", "Unit?", false),
        ("java.lang.String", "String", false),
        ("java.lang.Cloneable", "IntArray", false),
        ("java.util.List", "List<String>", false),
    ] {
        let descriptor = format!("module m {{ provides {service} with q.I; }}");
        let source =
            format!("package q\nobject I {{ @JvmStatic fun provider(): {result} = TODO() }}");
        let args = ["q.I", service];
        let fault = [(ProviderMethodReturnNotService, "⟦q.I⟧", &args[..])];
        Project::new(&[("m/module-info.java", &descriptor), ("m/q/I.kt", &source)])
            .with_archives(Archives::new().standard_jdk())
            .expect(
                result,
                "m/module-info.java",
                if invalid { &fault } else { &[] },
            );
    }
}
