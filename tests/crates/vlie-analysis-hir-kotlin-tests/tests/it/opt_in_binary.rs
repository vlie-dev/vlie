// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Markers and marked declarations read from class files, whose annotations
//! hold qualified names and constants where a source file holds names to
//! resolve.

use std::io::{Cursor, Write};
use std::sync::Arc;

use vlie_core::Language;
use vlie_diagnostics::DiagnosticKind::KOptInUsageError;
use vlie_salsa::{ClasspathInput, TestDb};
use vlie_test_mocks::MemoryArchiveSource;

use crate::support::{OPT_IN, Project};

/// An annotation in a class file: its internal name, and its member of an
/// enum type, as the member's name, the enum's internal name and the entry.
type Annotated<'a> = (&'a str, Option<(&'a str, &'a str, &'a str)>);

fn count(len: usize) -> [u8; 2] {
    u16::try_from(len).expect("a short list").to_be_bytes()
}

/// The constant pool of a class file (JVMS 4.4).
#[derive(Default)]
struct Pool {
    bytes: Vec<u8>,
    len: usize,
}

impl Pool {
    fn constant(&mut self, tag: u8, info: &[u8]) -> [u8; 2] {
        self.bytes.push(tag);
        self.bytes.extend(info);
        self.len += 1;
        count(self.len)
    }

    /// A `CONSTANT_Utf8`, whose NUL is the two bytes `C0 80`.
    fn utf8(&mut self, text: &str) -> [u8; 2] {
        let mut info = Vec::new();
        for c in text.chars() {
            match c {
                '\0' => info.extend([0xC0, 0x80]),
                _ => info.extend(c.encode_utf8(&mut [0; 4]).as_bytes()),
            }
        }
        let mut constant = count(info.len()).to_vec();
        constant.extend(info);
        self.constant(1, &constant)
    }

    fn class(&mut self, name: &str) -> [u8; 2] {
        let name = self.utf8(name);
        self.constant(7, &name)
    }

    fn integer(&mut self, value: u8) -> [u8; 2] {
        self.constant(3, &[0, 0, 0, value])
    }

    /// An annotation table attribute of `entries` (JVMS 4.7.16).
    fn table(&mut self, attribute: &str, entries: &[Vec<u8>]) -> Vec<u8> {
        let mut info = count(entries.len()).to_vec();
        info.extend(entries.concat());
        let mut table = self.utf8(attribute).to_vec();
        table.extend(
            u32::try_from(info.len())
                .expect("a short table")
                .to_be_bytes(),
        );
        table.extend(info);
        table
    }

    fn annotation(&mut self, &(name, member): &Annotated<'_>) -> Vec<u8> {
        let mut entry = self.utf8(&format!("L{name};")).to_vec();
        entry.extend(count(usize::from(member.is_some())));
        if let Some((member, class, constant)) = member {
            entry.extend(self.utf8(member));
            entry.push(b'e');
            entry.extend(self.utf8(&format!("L{class};")));
            entry.extend(self.utf8(constant));
        }
        entry
    }

    /// The `kotlin.Metadata` of the class `name`, which has the flags
    /// `flags` and one constructor without parameters.
    fn metadata(&mut self, name: &str, flags: [u8; 2]) -> Vec<u8> {
        // The string table holds one record, for `d2[0]`. The class writes
        // its flags, its name by that record, and its constructor.
        let message = [2, 0x0A, 0, 0x08, flags[0], flags[1], 0x18, 0, 0x42, 0];
        let data: String = std::iter::once('\0')
            .chain(message.map(char::from))
            .collect();
        let mut entry = self.utf8("Lkotlin/Metadata;").to_vec();
        entry.extend(count(4));
        entry.extend(self.utf8("k"));
        entry.push(b'I');
        entry.extend(self.integer(1));
        entry.extend(self.utf8("mv"));
        entry.extend([b'[', 0, 3]);
        for part in [2, 1, 0] {
            entry.push(b'I');
            entry.extend(self.integer(part));
        }
        for (member, text) in [("d1", data.as_str()), ("d2", name)] {
            entry.extend(self.utf8(member));
            entry.extend([b'[', 0, 1, b's']);
            entry.extend(self.utf8(text));
        }
        entry
    }
}

/// The class file kotlinc writes for the public class `name`, an annotation
/// class when `annotation` (JVMS 4.1).
fn class_file(name: &str, annotation: bool, annotations: &[Annotated<'_>]) -> Vec<u8> {
    let mut pool = Pool::default();
    let access: u16 = if annotation { 0x2601 } else { 0x0021 };
    let mut body = access.to_be_bytes().to_vec();
    body.extend(pool.class(name));
    body.extend(pool.class("java/lang/Object"));
    if annotation {
        body.extend(count(1));
        body.extend(pool.class("java/lang/annotation/Annotation"));
    } else {
        body.extend(count(0));
    }
    // No fields, and the constructor of a class that is no annotation.
    body.extend(count(0));
    body.extend(count(usize::from(!annotation)));
    if !annotation {
        body.extend([0, 1]);
        body.extend(pool.utf8("<init>"));
        body.extend(pool.utf8("()V"));
        body.extend(count(0));
    }
    body.extend(count(2));
    // Public and final, of the class kind 0 or 4, as a varint.
    let flags = if annotation {
        [0x86, 0x02]
    } else {
        [0x86, 0x00]
    };
    let metadata = pool.metadata(name, flags);
    body.extend(pool.table("RuntimeVisibleAnnotations", &[metadata]));
    // `BINARY` retention keeps an annotation from reflection.
    let entries: Vec<_> = annotations.iter().map(|a| pool.annotation(a)).collect();
    body.extend(pool.table("RuntimeInvisibleAnnotations", &entries));
    assemble(&pool, &body)
}

/// A member of a Java class file, and the annotations on it that have
/// binary retention.
struct JavaMember<'a> {
    name: &'a str,
    descriptor: &'a str,
    /// `ACC_STATIC` with `ACC_PUBLIC`, or `ACC_PUBLIC` alone.
    is_static: bool,
    annotations: &'a [Annotated<'a>],
}

impl JavaMember<'_> {
    fn write(&self, pool: &mut Pool) -> Vec<u8> {
        // A method without code is `native`.
        let native = self.descriptor.starts_with('(') && self.name != "<init>";
        let mut member = vec![u8::from(native), if self.is_static { 9 } else { 1 }];
        member.extend(pool.utf8(self.name));
        member.extend(pool.utf8(self.descriptor));
        member.extend(count(1));
        let entries: Vec<_> = (self.annotations.iter())
            .map(|a| pool.annotation(a))
            .collect();
        member.extend(pool.table("RuntimeInvisibleAnnotations", &entries));
        member
    }
}

/// The class file javac writes for the public class `name`, or for the
/// annotation interface when `annotation`.
fn java_class(
    name: &str,
    annotation: bool,
    annotations: &[Annotated<'_>],
    members: &[JavaMember<'_>],
) -> Vec<u8> {
    let mut pool = Pool::default();
    let access: u16 = if annotation { 0x2601 } else { 0x0021 };
    let mut body = access.to_be_bytes().to_vec();
    body.extend(pool.class(name));
    body.extend(pool.class("java/lang/Object"));
    body.extend(count(0));
    let (methods, fields): (Vec<_>, Vec<_>) =
        (members.iter()).partition(|member| member.descriptor.starts_with('('));
    for members in [fields, methods] {
        body.extend(count(members.len()));
        for member in members {
            body.extend(member.write(&mut pool));
        }
    }
    body.extend(count(1));
    let entries: Vec<_> = annotations.iter().map(|a| pool.annotation(a)).collect();
    body.extend(pool.table("RuntimeInvisibleAnnotations", &entries));
    assemble(&pool, &body)
}

fn assemble(pool: &Pool, body: &[u8]) -> Vec<u8> {
    let mut file = 0xCAFE_BABE_u32.to_be_bytes().to_vec();
    file.extend([0, 0, 0, 52]);
    file.extend(count(pool.len + 1));
    file.extend(&pool.bytes);
    file.extend(body);
    file
}

/// A database whose classpath is one archive of the original class file
/// bytes, by internal name, read through the in-memory archive source.
fn on_classpath(classes: &[(&str, Vec<u8>)]) -> TestDb {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in classes {
        zip.start_file(
            format!("{name}.class"),
            zip::write::SimpleFileOptions::default(),
        )
        .expect("a new entry");
        zip.write_all(bytes).expect("an entry in memory");
    }
    let archive = zip.finish().expect("an archive in memory").into_inner();
    let mut archives = MemoryArchiveSource::new();
    let library = archives.zip("mock/opt-in.jar", archive);
    let mut db = TestDb::new();
    archives.install(db.db_mut());
    let input = ClasspathInput::new(db.db(), Arc::from([library]));
    db.db_mut().set_classpath(input);
    db
}

const LEVEL: &str = "kotlin/RequiresOptIn$Level";

/// The name and the level in the class file decide, as a source marker's
/// do.
#[test]
fn a_binary_marker_requires_an_opt_in_unless_its_level_is_warning() {
    let experimental = "kotlin/Experimental$Level";
    for (meta, reported) in [
        (("kotlin/RequiresOptIn", None), true),
        (
            ("kotlin/RequiresOptIn", Some(("level", LEVEL, "ERROR"))),
            true,
        ),
        (
            ("kotlin/RequiresOptIn", Some(("level", LEVEL, "WARNING"))),
            false,
        ),
        (("kotlin/Experimental", None), true),
        (
            (
                "kotlin/Experimental",
                Some(("level", experimental, "WARNING")),
            ),
            false,
        ),
        (("kotlin/Deprecated", None), false),
        (("kotlin/internal/RequiresOptIn", None), false),
        (("other/RequiresOptIn", None), false),
        (("RequiresOptIn", None), false),
    ] {
        let db = on_classpath(&[
            ("lib/Marker", class_file("lib/Marker", true, &[meta])),
            (
                "lib/Api",
                class_file("lib/Api", false, &[("lib/Marker", None)]),
            ),
        ]);
        let used = if reported { "«Api()»" } else { "Api()" };
        let source = format!(
            "package app\nimport lib.Api\nimport lib.Marker\nfun use() {{ {used} }}\n\
             @OptIn(Marker::class) fun accepted() {{ Api() }}\n\
             @Marker fun propagated() {{ Api() }}"
        );
        let found = Project::in_db(db, &[OPT_IN], "src/Use.kt", &source).expect(KOptInUsageError);
        if reported {
            assert_eq!(found, [["Api", "Marker"]], "meta-annotation: {meta:?}");
        }
    }
}

/// Each marker of the class is required, and an annotation whose class is
/// on no classpath, or is no annotation class, marks nothing.
#[test]
fn a_binary_class_requires_each_of_its_markers() {
    let meta = &[("kotlin/RequiresOptIn", None)];
    let db = on_classpath(&[
        ("lib/First", class_file("lib/First", true, meta)),
        ("lib/Second", class_file("lib/Second", true, meta)),
        ("lib/Plain", class_file("lib/Plain", false, meta)),
        (
            "lib/Api",
            class_file(
                "lib/Api",
                false,
                &[
                    ("lib/First", None),
                    ("lib/Absent", None),
                    ("lib/Plain", None),
                    ("lib/Second", None),
                ],
            ),
        ),
    ]);
    let found = Project::in_db(
        db,
        &[OPT_IN],
        "src/Use.kt",
        "package app\nimport lib.*\nfun use() { ««Api()»» }\n\
         @OptIn(First::class, Second::class) fun accepted() { Api() }",
    )
    .expect(KOptInUsageError);
    assert_eq!(found, [["Api", "First"], ["Api", "Second"]]);
}

/// A class file writes no typealias, so a value a binary member gives is of
/// its class.
#[test]
fn a_receiver_from_a_binary_member_is_no_alias() {
    let db = on_classpath(&[(
        "lib/Factory",
        java_class(
            "lib/Factory",
            false,
            &[],
            &[JavaMember {
                name: "make",
                descriptor: "()Lapi/Marked;",
                is_static: true,
                annotations: &[],
            }],
        ),
    )]);
    let api = "package api\n@RequiresOptIn annotation class Marker\n\
               @Marker class Marked { fun own() = 1 }";
    Project::in_db(
        db,
        &[OPT_IN, api],
        "src/Use.kt",
        "package app\nimport lib.Factory\nfun use() = «Factory.make().own()»",
    )
    .expect(KOptInUsageError);
}

const HARD: &[Annotated<'_>] = &[("lib/Hard", None)];

/// The annotation interfaces `lib.Hard`, `lib.Mild` and `lib.Plain` of a
/// Java library: a marker, one whose level is a warning, and no marker.
fn java_markers() -> [(&'static str, Vec<u8>); 3] {
    let meta = |level| [("kotlin/RequiresOptIn", level)];
    let (hard, mild) = (meta(None), meta(Some(("level", LEVEL, "WARNING"))));
    [
        ("lib/Hard", java_class("lib/Hard", true, &hard, &[])),
        ("lib/Mild", java_class("lib/Mild", true, &mild, &[])),
        ("lib/Plain", java_class("lib/Plain", true, &[], &[])),
    ]
}

/// kotlinc reads the annotations a class file without Kotlin metadata has
/// on each member, whatever language declares the marker.
#[test]
fn a_marked_member_of_a_java_class_file_requires_an_opt_in() {
    let member = |name, descriptor, is_static, annotations| JavaMember {
        name,
        descriptor,
        is_static,
        annotations,
    };
    let members = [
        member("field", "I", false, HARD),
        member("free", "I", false, &[]),
        member("COUNT", "I", true, HARD),
        member("<init>", "()V", false, &[]),
        member("<init>", "(I)V", false, HARD),
        member("own", "()I", false, HARD),
        // The overload with another descriptor has no marker.
        member("own", "(I)I", false, &[]),
        member("shared", "()I", true, HARD),
        member("mild", "()I", false, &[("lib/Mild", None)]),
        member("plain", "()I", false, &[("lib/Plain", None)]),
        member("absent", "()I", false, &[("lib/Absent", None)]),
    ];
    let mut classes = java_markers().to_vec();
    classes.push(("lib/Api", java_class("lib/Api", false, &[], &members)));
    let db = on_classpath(&classes);
    let found = Project::in_db(
        db,
        &[OPT_IN],
        "src/Use.kt",
        "package app
import lib.Api
import lib.Hard
fun marked(a: Api) {
    «a.field»
    «Api.COUNT»
    «Api(1)»
    «a.own()»
    «Api.shared()»
}
fun free(a: Api) {
    a.free
    Api()
    a.own(1)
    a.mild()
    a.plain()
    a.absent()
}
@OptIn(Hard::class) fun accepted(a: Api) { a.field; Api(1); a.own(); Api.shared() }
@Hard fun propagated(a: Api) { a.field; Api(1); a.own(); Api.shared() }",
    )
    .expect(KOptInUsageError);
    let names: Vec<_> = found.iter().map(|args| args[0].as_str()).collect();
    assert_eq!(names, ["field", "COUNT", "Api", "own", "shared"]);
    assert!(found.iter().all(|args| args[1] == "Hard"), "{found:?}");
}

/// A marker on a Java class covers its constructor and its static members,
/// as one on a Kotlin class does.
#[test]
fn a_marked_java_class_file_requires_an_opt_in() {
    let members = ["<init>", "st", "inside"].map(|name| JavaMember {
        name,
        descriptor: "()V",
        is_static: name == "st",
        annotations: &[],
    });
    let mut classes = java_markers().to_vec();
    for (name, annotation) in [
        ("lib/Marked", "lib/Hard"),
        ("lib/Mildly", "lib/Mild"),
        ("lib/Plainly", "lib/Plain"),
    ] {
        classes.push((
            name,
            java_class(name, false, &[(annotation, None)], &members),
        ));
    }
    let db = on_classpath(&classes);
    Project::in_db(
        db,
        &[OPT_IN],
        "src/Use.kt",
        "package app
import lib.*
fun marked() { «Marked()»; «Marked.st()» }
fun free() { Mildly().inside(); Mildly.st(); Plainly().inside(); Plainly.st() }
@OptIn(Hard::class) fun accepted() { Marked().inside(); Marked.st() }",
    )
    .expect(KOptInUsageError);
}

/// A synthetic property has none of the annotations of its accessors, and a
/// use of it still needs what the class of its receiver does.
#[test]
fn a_synthetic_property_has_no_marker_of_its_accessors() {
    let accessor = |name, descriptor| JavaMember {
        name,
        descriptor,
        is_static: false,
        annotations: HARD,
    };
    let accessors = [accessor("getBean", "()I"), accessor("setBean", "(I)V")];
    let mut classes = java_markers().to_vec();
    classes.push(("lib/Api", java_class("lib/Api", false, &[], &accessors)));
    let plain = accessors.map(|member| JavaMember {
        annotations: &[],
        ..member
    });
    classes.push(("lib/Marked", java_class("lib/Marked", false, HARD, &plain)));
    let db = on_classpath(&classes);
    Project::in_db(
        db,
        &[OPT_IN],
        "src/Use.kt",
        "package app
import lib.*
typealias Alias = Marked
@OptIn(Hard::class) class Open : Marked()
fun use(a: Api, b: Api?) { a.bean; a.bean = 1; b?.bean; with(a) { bean } }
fun calls(a: Api) { «a.getBean()»; «a.setBean(1)» }
fun marked(m: Marked, n: Marked?) { «m.bean»; «m.getBean()»; «n?.bean»; with(m) { «bean» } }
fun written(m: Marked) { «m.bean» = 1 }
fun inherited(s: Open) = s.bean
fun renamed(m: Alias) = m.bean
@OptIn(Hard::class) fun accepted(m: Marked) = m.bean
fun <T, R> with(receiver: T, block: T.() -> R): R = receiver.block()",
    )
    .expect(KOptInUsageError);
}

/// The Java file `lib/<name>.java` of the workspace is read as its class
/// file is.
#[test]
fn a_marked_member_of_a_java_source_requires_an_opt_in() {
    let mut db = TestDb::new();
    for (name, body) in [
        (
            "Hard",
            "@RequiresOptIn(level = RequiresOptIn.Level.ERROR) public @interface Hard {}",
        ),
        (
            "Mild",
            "@RequiresOptIn(level = RequiresOptIn.Level.WARNING) public @interface Mild {}",
        ),
        ("Plain", "public @interface Plain {}"),
        (
            "Api",
            "public class Api {
                public Api() {}
                @Hard public Api(int n) {}
                @Hard public int field = 1;
                @Hard public int own() { return 1; }
                @Hard public static int shared() { return 1; }
                @Hard public int getBean() { return 1; }
                @Mild public int mild() { return 1; }
                @Plain public int plain() { return 1; }
            }",
        ),
        (
            "Marked",
            "@Hard public class Marked { public static int st() { return 1; } }",
        ),
    ] {
        let text = format!("package lib;\nimport kotlin.RequiresOptIn;\n{body}\n");
        db.add_file_at(&format!("lib/{name}.java"), &text, Language::Java);
    }
    Project::in_db(
        db,
        &[OPT_IN],
        "src/Use.kt",
        "package app
import lib.*
fun marked(a: Api) { «a.field»; «Api(1)»; «a.own()»; «Api.shared()» }
fun markedClass() { «Marked()»; «Marked.st()» }
fun free(a: Api) { Api(); a.mild(); a.plain(); a.bean; «a.getBean()» }
@OptIn(Hard::class) fun accepted(a: Api) { a.field; Api(1); a.own(); Marked.st() }",
    )
    .expect(KOptInUsageError);
}
