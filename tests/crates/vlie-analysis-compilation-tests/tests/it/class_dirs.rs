// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Class files written byte by byte into in-memory archives and a small JDK,
//! so a test states every fact the code under test reads from them.

use std::cell::RefCell;
use std::io::{Cursor, Write as _};
use std::path::PathBuf;

use rustc_hash::FxHashMap;
use vlie_salsa::{JarEntry, TestDb};
use vlie_test_mocks::MemoryArchiveSource;

pub(crate) const PUBLIC: u16 = 0x0001;
pub(crate) const STATIC: u16 = 0x0008;
pub(crate) const INTERFACE: u16 = 0x0200;
pub(crate) const ABSTRACT: u16 = 0x0400;
const ANNOTATION: u16 = 0x2000;
const ENUM: u16 = 0x4000;
const MODULE: u16 = 0x8000;

/// The class-file version javac 25 writes, the newest it reads in silence.
pub(crate) const JAVA_25: u16 = 69;

/// The value of an annotation element.
#[derive(Clone)]
pub(crate) enum Value {
    /// `(enum class, constant)`, the class by its internal name.
    Enum(&'static str, &'static str),
    Text(&'static str),
    List(Vec<Value>),
    Nested(Note),
}

/// An annotation: its interface's internal name and its element values.
#[derive(Clone)]
pub(crate) struct Note(
    pub(crate) &'static str,
    pub(crate) Vec<(&'static str, Value)>,
);

/// A method: its name, descriptor and access flags.
#[derive(Clone, Default)]
pub(crate) struct Method {
    name: &'static str,
    descriptor: &'static str,
    access: u16,
    /// The string constant its body returns.
    returns: Option<&'static str>,
    notes: Vec<Note>,
    /// The value an annotation interface's element has by default.
    default: Option<Value>,
}

impl Method {
    pub(crate) fn new(name: &'static str, descriptor: &'static str, access: u16) -> Self {
        Self {
            name,
            descriptor,
            access,
            ..Self::default()
        }
    }

    pub(crate) fn returning(self, constant: &'static str) -> Self {
        Self {
            returns: Some(constant),
            ..self
        }
    }

    pub(crate) fn note(mut self, note: Note) -> Self {
        self.notes.push(note);
        self
    }

    pub(crate) fn defaulting(self, value: Value) -> Self {
        Self {
            default: Some(value),
            ..self
        }
    }
}

/// A class file.
#[derive(Clone)]
pub(crate) struct ClassFile {
    /// The internal name, `p/Outer$Inner`.
    name: &'static str,
    access: u16,
    major: u16,
    minor: u16,
    superclass: &'static str,
    interfaces: Vec<&'static str>,
    /// `(name, descriptor, access)` of each field.
    fields: Vec<(&'static str, &'static str, u16)>,
    methods: Vec<Method>,
    notes: Vec<Note>,
    /// The names of attributes that list nothing.
    attributes: Vec<&'static str>,
    invalid_utf8: bool,
}

impl ClassFile {
    /// A public class with a public constructor that takes nothing.
    pub(crate) fn class(name: &'static str) -> Self {
        Self::of(name, PUBLIC | 0x0020).method(Method::new("<init>", "()V", PUBLIC))
    }

    pub(crate) fn interface(name: &'static str) -> Self {
        Self::of(name, PUBLIC | INTERFACE | ABSTRACT)
    }

    pub(crate) fn annotation(name: &'static str) -> Self {
        Self {
            interfaces: vec!["java/lang/annotation/Annotation"],
            ..Self::of(name, PUBLIC | INTERFACE | ABSTRACT | ANNOTATION)
        }
    }

    /// An enum class that declares `constants`.
    pub(crate) fn enumeration(name: &'static str, constants: &[&'static str]) -> Self {
        let descriptor: &'static str = format!("L{name};").leak();
        Self {
            superclass: "java/lang/Enum",
            fields: constants
                .iter()
                .map(|constant| (*constant, descriptor, PUBLIC | STATIC | ENUM | 0x0010))
                .collect(),
            ..Self::of(name, PUBLIC | ENUM | 0x0030)
        }
    }

    /// A class file of `name` with the flags `access` and no member.
    pub(crate) fn of(name: &'static str, access: u16) -> Self {
        Self {
            name,
            access,
            major: JAVA_25,
            minor: 0,
            superclass: "java/lang/Object",
            interfaces: Vec::new(),
            fields: Vec::new(),
            methods: Vec::new(),
            notes: Vec::new(),
            attributes: Vec::new(),
            invalid_utf8: false,
        }
    }

    pub(crate) fn version(self, major: u16, minor: u16) -> Self {
        Self {
            major,
            minor,
            ..self
        }
    }

    pub(crate) fn extends(self, superclass: &'static str) -> Self {
        Self { superclass, ..self }
    }

    pub(crate) fn implements(mut self, interface: &'static str) -> Self {
        self.interfaces.push(interface);
        self
    }

    pub(crate) fn field(
        mut self,
        name: &'static str,
        descriptor: &'static str,
        access: u16,
    ) -> Self {
        self.fields.push((name, descriptor, access));
        self
    }

    pub(crate) fn method(mut self, method: Method) -> Self {
        self.methods.push(method);
        self
    }

    pub(crate) fn note(mut self, note: Note) -> Self {
        self.notes.push(note);
        self
    }

    /// Adds an attribute `name` that lists nothing, such as an empty `Record`.
    pub(crate) fn attribute(mut self, name: &'static str) -> Self {
        self.attributes.push(name);
        self
    }

    /// Adds a string constant that isn't modified UTF-8.
    pub(crate) fn invalid_utf8(self) -> Self {
        Self {
            invalid_utf8: true,
            ..self
        }
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut pool = Pool::default();
        let mut body = Vec::new();
        let this = pool.named(7, self.name);
        let superclass = match self.name {
            "java/lang/Object" => 0,
            _ => pool.named(7, self.superclass),
        };
        push(&mut body, &[self.access, this, superclass]);
        push(&mut body, &[self.interfaces.len() as u16]);
        for interface in &self.interfaces {
            push(&mut body, &[pool.named(7, interface)]);
        }
        push(&mut body, &[self.fields.len() as u16]);
        for (name, descriptor, access) in &self.fields {
            let (name, descriptor) = (pool.utf8(name), pool.utf8(descriptor));
            push(&mut body, &[*access, name, descriptor, 0]);
        }
        push(&mut body, &[self.methods.len() as u16]);
        for method in &self.methods {
            let (name, descriptor) = (pool.utf8(method.name), pool.utf8(method.descriptor));
            push(&mut body, &[method.access, name, descriptor]);
            let attributes = [
                method.returns.is_some(),
                method.default.is_some(),
                !method.notes.is_empty(),
            ];
            push(
                &mut body,
                &[attributes.iter().filter(|a| **a).count() as u16],
            );
            if let Some(constant) = method.returns {
                let [_, index] = pool.string(constant).to_be_bytes();
                // `ldc` of the constant and `areturn`.
                let code = [0, 1, 0, 1, 0, 0, 0, 3, 0x12, index, 0xB0, 0, 0, 0, 0];
                attribute(&mut pool, &mut body, "Code", &code);
            }
            if let Some(default) = &method.default {
                let mut data = Vec::new();
                value(&mut pool, &mut data, default);
                attribute(&mut pool, &mut body, "AnnotationDefault", &data);
            }
            if !method.notes.is_empty() {
                annotations(&mut pool, &mut body, &method.notes);
            }
        }
        let notes = u16::from(!self.notes.is_empty());
        push(&mut body, &[notes + self.attributes.len() as u16]);
        if notes > 0 {
            annotations(&mut pool, &mut body, &self.notes);
        }
        for name in &self.attributes {
            attribute(&mut pool, &mut body, name, &[0, 0]);
        }
        if self.invalid_utf8 {
            pool.entry(vec![1, 0, 2, 0xC3, 0xFF]);
        }
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE];
        push(&mut out, &[self.minor, self.major]);
        pool.finish(&mut out, &body);
        out
    }
}

/// A `module-info` class: its name, the modules it requires and the packages
/// it exports to every module.
pub(crate) struct ModuleInfo(
    pub(crate) &'static str,
    pub(crate) &'static [&'static str],
    pub(crate) &'static [&'static str],
);

impl ModuleInfo {
    fn bytes(&self) -> Vec<u8> {
        let Self(name, requires, exports) = self;
        let mut pool = Pool::default();
        let mut body = Vec::new();
        push(
            &mut body,
            &[MODULE, pool.named(7, "module-info"), 0, 0, 0, 0, 1],
        );
        let mut module = Vec::new();
        push(&mut module, &[pool.named(19, name), 0, 0]);
        push(&mut module, &[requires.len() as u16]);
        for name in *requires {
            push(&mut module, &[pool.named(19, name), 0, 0]);
        }
        push(&mut module, &[exports.len() as u16]);
        for package in *exports {
            push(
                &mut module,
                &[pool.named(20, &package.replace('.', "/")), 0, 0],
            );
        }
        push(&mut module, &[0, 0, 0]);
        attribute(&mut pool, &mut body, "Module", &module);
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
        pool.finish(&mut out, &body);
        out
    }
}

/// A constant pool under construction.
#[derive(Default)]
struct Pool {
    bytes: Vec<u8>,
    indexes: FxHashMap<Vec<u8>, u16>,
}

impl Pool {
    fn entry(&mut self, entry: Vec<u8>) -> u16 {
        let next = self.indexes.len() as u16 + 1;
        *self.indexes.entry(entry.clone()).or_insert_with(|| {
            self.bytes.extend(entry);
            next
        })
    }

    fn utf8(&mut self, text: &str) -> u16 {
        let mut entry = vec![1];
        entry.extend((text.len() as u16).to_be_bytes());
        entry.extend(text.as_bytes());
        self.entry(entry)
    }

    /// A class (7), string (8), module (19) or package (20) whose text is a
    /// UTF-8 constant.
    fn named(&mut self, tag: u8, name: &str) -> u16 {
        let [high, low] = self.utf8(name).to_be_bytes();
        self.entry(vec![tag, high, low])
    }

    fn string(&mut self, text: &str) -> u16 {
        self.named(8, text)
    }

    /// Writes the pool and the class's `body` after it.
    fn finish(&self, out: &mut Vec<u8>, body: &[u8]) {
        push(out, &[self.indexes.len() as u16 + 1]);
        out.extend(&self.bytes);
        out.extend(body);
    }
}

fn push(out: &mut Vec<u8>, words: &[u16]) {
    out.extend(words.iter().flat_map(|word| word.to_be_bytes()));
}

fn attribute(pool: &mut Pool, out: &mut Vec<u8>, name: &str, data: &[u8]) {
    push(out, &[pool.utf8(name)]);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
}

fn annotations(pool: &mut Pool, out: &mut Vec<u8>, notes: &[Note]) {
    let mut data = Vec::new();
    push(&mut data, &[notes.len() as u16]);
    for note in notes {
        annotation(pool, &mut data, note);
    }
    attribute(pool, out, "RuntimeVisibleAnnotations", &data);
}

fn annotation(pool: &mut Pool, out: &mut Vec<u8>, Note(interface, elements): &Note) {
    let interface = pool.utf8(&format!("L{interface};"));
    push(out, &[interface, elements.len() as u16]);
    for (name, element) in elements {
        push(out, &[pool.utf8(name)]);
        value(pool, out, element);
    }
}

fn value(pool: &mut Pool, out: &mut Vec<u8>, element: &Value) {
    match element {
        Value::Enum(class, constant) => {
            out.push(b'e');
            let class = pool.utf8(&format!("L{class};"));
            push(out, &[class, pool.utf8(constant)]);
        }
        Value::Text(text) => {
            out.push(b's');
            push(out, &[pool.utf8(text)]);
        }
        Value::List(elements) => {
            out.push(b'[');
            push(out, &[elements.len() as u16]);
            for element in elements {
                value(pool, out, element);
            }
        }
        Value::Nested(note) => {
            out.push(b'@');
            annotation(pool, out, note);
        }
    }
}

/// The immutable archive snapshots built by one test.
pub(crate) struct Archives(RefCell<MemoryArchiveSource>);

impl Archives {
    pub(crate) fn new() -> Self {
        Self(RefCell::new(MemoryArchiveSource::new()))
    }

    fn path(name: &str) -> PathBuf {
        PathBuf::from("/virtual/compilation-archives").join(name)
    }

    /// Installs the immutable snapshot of the archives built so far.
    pub(crate) fn install(&self, db: &mut TestDb) {
        self.0.borrow().install(db.db_mut());
    }

    /// The class directory `name` with the class files `classes`.
    pub(crate) fn classes(&self, name: &str, classes: &[ClassFile]) -> JarEntry {
        self.services(name, classes, &[])
    }

    /// The class directory `name` with the class files `classes` and, for
    /// each service, the text of its file in `META-INF/services`.
    pub(crate) fn services(
        &self,
        name: &str,
        classes: &[ClassFile],
        services: &[(&str, &str)],
    ) -> JarEntry {
        let files = classes
            .iter()
            .map(|class| (format!("{}.class", class.name), class.bytes()))
            .chain(services.iter().map(|(service, text)| {
                let path = format!("META-INF/services/{service}");
                (path, text.as_bytes().to_vec())
            }));
        self.directory(name, files)
    }

    /// The module directory `name` of `module`, with the class files
    /// `classes`.
    pub(crate) fn module(
        &self,
        name: &str,
        module: &ModuleInfo,
        classes: &[ClassFile],
    ) -> JarEntry {
        let files = classes
            .iter()
            .map(|class| (format!("{}.class", class.name), class.bytes()))
            .chain([("module-info.class".to_owned(), module.bytes())]);
        self.directory(name, files)
    }

    /// The directory `name` of `files`, under its content identity.
    pub(crate) fn directory(
        &self,
        name: &str,
        files: impl IntoIterator<Item = (String, Vec<u8>)>,
    ) -> JarEntry {
        self.0.borrow_mut().directory(Self::path(name), files)
    }

    /// The archive `name` of `classes`, which its file name alone makes an
    /// automatic module of.
    pub(crate) fn jar(&self, name: &str, classes: &[ClassFile]) -> JarEntry {
        let files: Vec<_> = classes
            .iter()
            .map(|class| (format!("{}.class", class.name), class.bytes()))
            .collect();
        self.0
            .borrow_mut()
            .zip(Self::path(name), zip_archive(&files))
    }

    /// The `ct.sym` of a JDK that holds modules at each of `releases`, one
    /// entry of the class path for each.
    pub(crate) fn jdk(&self, releases: &[(u16, &[ModuleInfo])]) -> Vec<JarEntry> {
        let mut files = Vec::new();
        for (release, modules) in releases {
            // `ct.sym` names a release by one base-36 digit.
            let digit = char::from_digit((*release).into(), 36).unwrap();
            let digit = digit.to_ascii_uppercase();
            files.extend(modules.iter().map(|module| {
                let name = format!("{digit}/{}/module-info.sig", module.0);
                (name, module.bytes())
            }));
        }
        let archive = self
            .0
            .borrow_mut()
            .zip(Self::path("ct.sym"), zip_archive(&files));
        releases
            .iter()
            .map(|(release, _)| JarEntry::at_release(archive.path.clone(), archive.hash, *release))
            .collect()
    }
}

/// Writes an archive's bytes in memory for the real ZIP decoder.
fn zip_archive(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in files {
        zip.start_file(name.as_str(), options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
