// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rules on an implementation the module reads from a class file: each
//! is one of another module, and javac 25 checks the class as it checks a
//! source one (JLS 7.7.4). The expected faults are those it reports for
//! class files with the same members.

use vlie_diagnostics::DiagnosticKind::{
    self, InvalidServiceImplementation, ProviderMethodReturnNotService,
    ServiceImplementationConstructorNotPublic, ServiceImplementationIsInner,
    ServiceImplementationNotInModule, ServiceImplementationWithoutNoArgsConstructor,
};

use crate::archives::{
    ABSTRACT, Archives, ClassFile, ENUM, ModuleInfo, PRIVATE, PROTECTED, PUBLIC, STATIC,
};
use crate::project::{DiagnosticProject as _, Expected, Project};

const SERVICE: &[&str] = &["lp/S"];
const ACC_SUPER: u16 = 0x0020;

/// Asserts the fault of each class of a library module `lib` that a module
/// names as an implementation of the library's `lp.S`.
fn expect_faults(classes: &[(ClassFile<'_>, Option<DiagnosticKind>)]) {
    let lib = ModuleInfo {
        name: "lib",
        exports: &[("lp", &[])],
        ..ModuleInfo::default()
    };
    let mut files = vec![ClassFile::interface("lp/S"), ClassFile::class("lp/O")];
    files.extend(classes.iter().map(|(class, _)| *class));
    let names: Vec<String> = classes
        .iter()
        .map(|(class, _)| class.name.replace(['/', '$'], "."))
        .collect();
    let descriptor = format!(
        "module m {{ requires lib; provides lp.S with {}; }}",
        names.join(", "),
    );
    let with_service: Vec<[&str; 2]> = names.iter().map(|name| [name.as_str(), "lp.S"]).collect();
    let places: Vec<String> = names.iter().map(|name| format!("⟦{name}⟧")).collect();
    let mut expected: Vec<Expected<'_>> = Vec::new();
    for (((_, fault), args), place) in classes.iter().zip(&with_service).zip(&places) {
        expected.push((ServiceImplementationNotInModule, "⟦provides⟧", &args[..1]));
        let Some(fault) = fault else {
            continue;
        };
        let args = match fault {
            InvalidServiceImplementation | ProviderMethodReturnNotService => &args[..],
            _ => &args[..1],
        };
        expected.push((*fault, place, args));
    }
    Project::new(&[("m/module-info.java", &descriptor)])
        .with_archives(
            Archives::new()
                .standard_jdk()
                .jar("lib.jar", Some(lib), &files),
        )
        .javac(&["--module-path", "{lib}/lib.jar"])
        .expect(&descriptor, "m/module-info.java", &expected);
}

/// A class of the library that implements the service.
fn provider(name: &str) -> ClassFile<'_> {
    ClassFile {
        interfaces: SERVICE,
        ..ClassFile::class(name)
    }
}

#[test]
fn a_class_file_needs_a_public_constructor_without_parameters() {
    expect_faults(&[
        (
            provider("lp/Good").methods(&[("<init>", "()V", PUBLIC)]),
            None,
        ),
        (
            provider("lp/Both").methods(&[("<init>", "(I)V", PRIVATE), ("<init>", "()V", PUBLIC)]),
            None,
        ),
        (
            provider("lp/Args").methods(&[("<init>", "(I)V", PUBLIC)]),
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        (
            provider("lp/Own").methods(&[("<init>", "()V", PRIVATE)]),
            Some(ServiceImplementationConstructorNotPublic),
        ),
        (
            provider("lp/Plain").methods(&[("<init>", "()V", 0), ("<init>", "(I)V", PUBLIC)]),
            Some(ServiceImplementationConstructorNotPublic),
        ),
        (
            provider("lp/Kept").methods(&[("<init>", "()V", PROTECTED)]),
            Some(ServiceImplementationConstructorNotPublic),
        ),
    ]);
}

#[test]
fn a_class_file_is_a_concrete_subtype_of_the_service() {
    let constructor = &[("<init>", "()V", PUBLIC)];
    expect_faults(&[
        (
            ClassFile::class("lp/Other").methods(constructor),
            Some(InvalidServiceImplementation),
        ),
        (
            ClassFile {
                access: PUBLIC | ACC_SUPER | ABSTRACT,
                ..provider("lp/Abstract")
            }
            .methods(constructor),
            Some(InvalidServiceImplementation),
        ),
        (
            ClassFile {
                interfaces: SERVICE,
                ..ClassFile::interface("lp/Sub")
            },
            Some(InvalidServiceImplementation),
        ),
    ]);
}

/// The attribute of a member class, and not its own flags, says whether it is
/// static.
#[test]
fn a_member_class_file_is_static() {
    expect_faults(&[
        (
            ClassFile {
                nested: &[PUBLIC | STATIC],
                ..provider("lp/O$Static")
            }
            .methods(&[("<init>", "()V", PUBLIC)]),
            None,
        ),
        (
            ClassFile {
                nested: &[PUBLIC],
                ..provider("lp/O$Inner")
            }
            .methods(&[("<init>", "(Llp/O;)V", PUBLIC)]),
            Some(ServiceImplementationIsInner),
        ),
    ]);
}

/// The descriptor of an enum's constructor starts with the name and ordinal
/// its constants have, which its source does not declare.
#[test]
fn an_enum_class_file_has_a_private_constructor() {
    let enumeration = |name| ClassFile {
        access: PUBLIC | ACC_SUPER | ENUM,
        ..provider(name)
    };
    expect_faults(&[
        (
            enumeration("lp/Plain").methods(&[("<init>", "(Ljava/lang/String;I)V", PRIVATE)]),
            Some(ServiceImplementationConstructorNotPublic),
        ),
        (
            enumeration("lp/Sized").methods(&[("<init>", "(Ljava/lang/String;II)V", PRIVATE)]),
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
        (
            provider("lp/Named").methods(&[("<init>", "(Ljava/lang/String;I)V", PRIVATE)]),
            Some(ServiceImplementationWithoutNoArgsConstructor),
        ),
    ]);
}

/// Only the public static `provider()` the class itself declares replaces
/// the constructor and waives the other rules.
#[test]
fn the_provider_method_of_a_class_file_returns_the_service() {
    const FACTORY: u16 = PUBLIC | STATIC;
    let returns = |name, method: &'static [(&'static str, &'static str, u16)]| {
        ClassFile::class(name).methods(method)
    };
    expect_faults(&[
        (
            returns(
                "lp/Gives",
                &[
                    ("<init>", "()V", PRIVATE),
                    ("provider", "()Llp/S;", FACTORY),
                ],
            ),
            None,
        ),
        (
            returns(
                "lp/GivesObject",
                &[("provider", "()Ljava/lang/Object;", FACTORY)],
            ),
            Some(ProviderMethodReturnNotService),
        ),
        (
            returns("lp/GivesNothing", &[("provider", "()V", FACTORY)]),
            Some(ProviderMethodReturnNotService),
        ),
        (
            returns("lp/GivesArray", &[("provider", "()[Llp/S;", FACTORY)]),
            Some(ProviderMethodReturnNotService),
        ),
        (
            returns("lp/OfInstance", &[("provider", "()Llp/S;", PUBLIC)]),
            Some(InvalidServiceImplementation),
        ),
        (
            returns("lp/OfArgument", &[("provider", "(I)Llp/S;", FACTORY)]),
            Some(InvalidServiceImplementation),
        ),
        (
            returns("lp/OfItself", &[("provider", "()Llp/S;", STATIC)]),
            Some(InvalidServiceImplementation),
        ),
    ]);
}

/// A type variable is a subtype of each of its bounds (JLS 4.4), of which
/// the descriptor keeps the first.
#[test]
fn a_type_variable_a_provider_method_returns_counts_by_its_bounds() {
    let method: &[(&str, &str, u16)] = &[("provider", "()Ljava/lang/Object;", PUBLIC | STATIC)];
    expect_faults(&[
        (
            ClassFile {
                signatures: &[("provider", "<T:Ljava/lang/Object;:Llp/S;>()TT;")],
                ..ClassFile::class("lp/Bounded")
            }
            .methods(method),
            None,
        ),
        (
            ClassFile {
                signatures: &[("provider", "<T:Ljava/lang/Object;>()TT;")],
                ..ClassFile::class("lp/Unbounded")
            }
            .methods(method),
            Some(ProviderMethodReturnNotService),
        ),
        (
            ClassFile {
                signatures: &[("provider", "<A:Ljava/lang/Object;:Llp/S;B:TA;>()TB;")],
                ..ClassFile::class("lp/TransitivelyBounded")
            }
            .methods(method),
            None,
        ),
        (
            ClassFile {
                signatures: &[("provider", "<A:Ljava/lang/Object;B:TA;>()TB;")],
                ..ClassFile::class("lp/TransitivelyUnbounded")
            }
            .methods(method),
            Some(ProviderMethodReturnNotService),
        ),
    ]);
}

/// The JDK's signature files leave private members out, so one with no
/// constructor at all has private ones, of which it doesn't tell the
/// parameters. javac reads the same files only with `--release`.
#[test]
fn a_class_file_that_lists_no_constructor_is_not_judged_by_one() {
    expect_faults(&[(provider("lp/Stripped"), None)]);
}

/// The service comes from a class file and the implementation from source.
#[test]
fn a_source_class_implements_a_service_of_a_library() {
    let lib = ModuleInfo {
        name: "lib",
        exports: &[("lp", &[])],
        ..ModuleInfo::default()
    };
    let classes = [
        ClassFile::interface("lp/S"),
        provider("lp/Base").methods(&[("<init>", "()V", PROTECTED)]),
    ];
    let fault = |kind, args| vec![(kind, "⟦q.I⟧", args)];
    let both: &[&str] = &["q.I", "lp.S"];
    let cases: &[(&str, Vec<Expected<'_>>)] = &[
        ("public class I implements lp.S {}", Vec::new()),
        ("public class I extends lp.Base {}", Vec::new()),
        (
            "public class I { public static lp.Base provider() { return null; } }",
            Vec::new(),
        ),
        (
            "public class I {}",
            fault(InvalidServiceImplementation, both),
        ),
        (
            "public abstract class I extends lp.Base {}",
            fault(InvalidServiceImplementation, both),
        ),
        (
            "public class I extends lp.Base { I() {} }",
            fault(ServiceImplementationConstructorNotPublic, &both[..1]),
        ),
        (
            "public class I { public static Object provider() { return null; } }",
            fault(ProviderMethodReturnNotService, both),
        ),
    ];
    for (class, expected) in cases {
        Project::new(&[
            (
                "m/module-info.java",
                "module m { requires lib; provides lp.S with q.I; }",
            ),
            ("m/q/I.java", &format!("package q; {class}")),
        ])
        .with_archives(
            Archives::new()
                .standard_jdk()
                .jar("lib.jar", Some(lib), &classes),
        )
        .javac(&["--module-path", "{lib}/lib.jar"])
        .expect(class, "m/module-info.java", expected);
    }
}
