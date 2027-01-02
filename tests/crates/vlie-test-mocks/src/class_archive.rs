// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory class archives for tests of JVM declarations and resolution.

use std::io::{Cursor, Write as _};
use std::path::PathBuf;
use std::sync::Arc;
use vlie_salsa::{ClasspathInput, JarEntry, TestDb};

/// Install a ZIP archive whose entries are supplied entirely in memory.
/// Reusing the logical name replaces the classpath input at the same
/// position, preserving classpath order and invalidating affected queries.
pub fn install_class_archive(db: &mut TestDb, name: &str, entries: &[(&str, &[u8])]) {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (path, bytes) in entries {
        zip.start_file(*path, zip::write::SimpleFileOptions::default())
            .expect("test archive entry");
        zip.write_all(bytes).expect("test archive bytes");
    }
    let bytes = zip.finish().expect("test archive directory").into_inner();
    let path = PathBuf::from(name);
    let entry = JarEntry::from_memory(path.clone(), Arc::from(bytes));
    let mut jars = db
        .db()
        .classpath()
        .map_or_else(Vec::new, |cp| cp.jars(db.db()).to_vec());
    if let Some(position) = jars.iter().position(|jar| jar.path == path) {
        jars[position] = entry;
    } else {
        jars.push(entry);
    }
    let cp = ClasspathInput::new(db.db(), Arc::from(jars));
    db.db_mut().set_classpath(cp);
}

/// The declaration metadata needed to construct a small JVM class file.
/// Names and descriptors use JVM internal spelling. An empty superclass
/// name represents `java/lang/Object`'s missing superclass.
pub struct ClassFileSpec<'a> {
    pub internal_name: &'a str,
    pub super_internal: &'a str,
    pub access_flags: u16,
    pub major: u16,
    pub minor: u16,
    pub signature: Option<&'a str>,
    pub interfaces: &'a [&'a str],
    pub inner_classes: &'a [InnerClassSpec<'a>],
    pub permitted_subclasses: Option<&'a [&'a str]>,
    pub methods: &'a [ClassMemberSpec<'a>],
    pub fields: &'a [ClassMemberSpec<'a>],
    pub annotations: &'a [&'a str],
    /// Annotations with one boolean element (descriptor, element, value).
    pub boolean_annotations: &'a [(&'a str, &'a str, bool)],
    /// `Some(true)` encodes `@Deprecated(forRemoval = true)`.
    pub deprecated: Option<bool>,
}

impl Default for ClassFileSpec<'_> {
    fn default() -> Self {
        Self {
            internal_name: "Fixture",
            super_internal: "java/lang/Object",
            access_flags: 0x0021,
            major: 65,
            minor: 0,
            signature: None,
            interfaces: &[],
            inner_classes: &[],
            permitted_subclasses: None,
            methods: &[],
            fields: &[],
            annotations: &[],
            boolean_annotations: &[],
            deprecated: None,
        }
    }
}

/// One class-file field or method declaration, with its optional attributes.
pub struct ClassMemberSpec<'a> {
    pub name: &'a str,
    pub descriptor: &'a str,
    pub access_flags: u16,
    pub signature: Option<&'a str>,
    pub deprecated: Option<bool>,
    pub annotations: &'a [&'a str],
    pub constant_int: Option<i32>,
    pub constant_string: Option<&'a str>,
}

impl Default for ClassMemberSpec<'_> {
    fn default() -> Self {
        Self {
            name: "member",
            descriptor: "()V",
            access_flags: 0x0001,
            signature: None,
            deprecated: None,
            annotations: &[],
            constant_int: None,
            constant_string: None,
        }
    }
}

/// The JVM `InnerClasses` attribute entry for a member, local or anonymous
/// class. Absence of the outer or simple name is encoded as index zero.
pub struct InnerClassSpec<'a> {
    pub internal_name: &'a str,
    pub outer_internal: Option<&'a str>,
    pub inner_simple: Option<&'a str>,
    pub access_flags: u16,
}

/// A tiny writer for the constant-pool entries used by declaration fixtures.
struct ConstantPool {
    count: u16,
    bytes: Vec<u8>,
}

impl ConstantPool {
    fn new() -> Self {
        Self {
            count: 1,
            bytes: Vec::new(),
        }
    }

    fn entry(&mut self, tag: u8, data: &[u8]) -> u16 {
        let index = self.count;
        self.count += 1;
        self.bytes.push(tag);
        self.bytes.extend_from_slice(data);
        index
    }

    fn utf8(&mut self, text: &str) -> u16 {
        let utf8 = cesu8::to_java_cesu8(text);
        let mut data = short(utf8.len()).to_be_bytes().to_vec();
        data.extend_from_slice(&utf8);
        self.entry(1, &data)
    }

    fn class(&mut self, name: &str) -> u16 {
        let name = self.utf8(name);
        self.entry(7, &name.to_be_bytes())
    }

    fn integer(&mut self, value: i32) -> u16 {
        self.entry(3, &value.to_be_bytes())
    }

    fn string(&mut self, value: &str) -> u16 {
        let name = self.utf8(value);
        self.entry(8, &name.to_be_bytes())
    }
}

fn short(count: usize) -> u16 {
    u16::try_from(count).expect("small class fixture")
}

struct Attributes(Vec<(u16, Vec<u8>)>);

impl Attributes {
    fn new() -> Self {
        Self(Vec::new())
    }

    fn add(&mut self, pool: &mut ConstantPool, name: &str, data: Vec<u8>) {
        self.0.push((pool.utf8(name), data));
    }

    fn signature(&mut self, pool: &mut ConstantPool, signature: Option<&str>) {
        if let Some(signature) = signature {
            let index = pool.utf8(signature);
            self.add(pool, "Signature", index.to_be_bytes().to_vec());
        }
    }

    fn annotations(
        &mut self,
        pool: &mut ConstantPool,
        annotations: &[&str],
        boolean_annotations: &[(&str, &str, bool)],
        deprecated: Option<bool>,
    ) {
        if annotations.is_empty() && boolean_annotations.is_empty() && deprecated.is_none() {
            return;
        }
        let count =
            annotations.len() + boolean_annotations.len() + usize::from(deprecated.is_some());
        let mut bytes = short(count).to_be_bytes().to_vec();
        for annotation in annotations {
            bytes.extend(pool.utf8(annotation).to_be_bytes());
            bytes.extend(0u16.to_be_bytes());
        }
        for &(annotation, element, value) in boolean_annotations {
            bytes.extend(pool.utf8(annotation).to_be_bytes());
            bytes.extend(1u16.to_be_bytes());
            bytes.extend(pool.utf8(element).to_be_bytes());
            bytes.push(b'Z');
            bytes.extend(pool.integer(i32::from(value)).to_be_bytes());
        }
        if let Some(removal) = deprecated {
            self.add(pool, "Deprecated", Vec::new());
            bytes.extend(pool.utf8("Ljava/lang/Deprecated;").to_be_bytes());
            bytes.extend(1u16.to_be_bytes());
            bytes.extend(pool.utf8("forRemoval").to_be_bytes());
            bytes.push(b'Z');
            bytes.extend(pool.integer(i32::from(removal)).to_be_bytes());
        }
        self.add(pool, "RuntimeVisibleAnnotations", bytes);
    }

    fn write(self, out: &mut Vec<u8>) {
        out.extend(short(self.0.len()).to_be_bytes());
        for (name, data) in self.0 {
            out.extend(name.to_be_bytes());
            out.extend(
                u32::try_from(data.len())
                    .expect("small attribute")
                    .to_be_bytes(),
            );
            out.extend(data);
        }
    }
}

fn write_members(pool: &mut ConstantPool, members: &[ClassMemberSpec<'_>], out: &mut Vec<u8>) {
    out.extend(short(members.len()).to_be_bytes());
    for member in members {
        out.extend(member.access_flags.to_be_bytes());
        out.extend(pool.utf8(member.name).to_be_bytes());
        out.extend(pool.utf8(member.descriptor).to_be_bytes());
        let mut attributes = Attributes::new();
        attributes.signature(pool, member.signature);
        attributes.annotations(pool, member.annotations, &[], member.deprecated);
        let constant = member
            .constant_int
            .map(|value| pool.integer(value))
            .or_else(|| member.constant_string.map(|value| pool.string(value)));
        if let Some(constant) = constant {
            attributes.add(pool, "ConstantValue", constant.to_be_bytes().to_vec());
        }
        attributes.write(out);
    }
}

/// Construct class-file bytes with explicit JVM declaration metadata.
/// The result is a declaration fixture, without executable method code.
pub fn class_file_bytes(spec: &ClassFileSpec<'_>) -> Vec<u8> {
    let mut pool = ConstantPool::new();
    let mut declarations = spec.access_flags.to_be_bytes().to_vec();
    declarations.extend(pool.class(spec.internal_name).to_be_bytes());
    let super_class = if spec.super_internal.is_empty() {
        0
    } else {
        pool.class(spec.super_internal)
    };
    declarations.extend(super_class.to_be_bytes());
    declarations.extend(short(spec.interfaces.len()).to_be_bytes());
    for interface in spec.interfaces {
        declarations.extend(pool.class(interface).to_be_bytes());
    }
    write_members(&mut pool, spec.fields, &mut declarations);
    write_members(&mut pool, spec.methods, &mut declarations);
    let mut attributes = Attributes::new();
    attributes.signature(&mut pool, spec.signature);
    attributes.annotations(
        &mut pool,
        spec.annotations,
        spec.boolean_annotations,
        spec.deprecated,
    );
    if !spec.inner_classes.is_empty() {
        let mut inner = short(spec.inner_classes.len()).to_be_bytes().to_vec();
        for class in spec.inner_classes {
            inner.extend(pool.class(class.internal_name).to_be_bytes());
            inner.extend(
                class
                    .outer_internal
                    .map_or(0, |name| pool.class(name))
                    .to_be_bytes(),
            );
            inner.extend(
                class
                    .inner_simple
                    .map_or(0, |name| pool.utf8(name))
                    .to_be_bytes(),
            );
            inner.extend(class.access_flags.to_be_bytes());
        }
        attributes.add(&mut pool, "InnerClasses", inner);
    }
    if let Some(permitted) = spec.permitted_subclasses {
        let mut subclasses = short(permitted.len()).to_be_bytes().to_vec();
        for subclass in permitted {
            subclasses.extend(pool.class(subclass).to_be_bytes());
        }
        attributes.add(&mut pool, "PermittedSubclasses", subclasses);
    }
    attributes.write(&mut declarations);
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE];
    bytes.extend(spec.minor.to_be_bytes());
    bytes.extend(spec.major.to_be_bytes());
    bytes.extend(pool.count.to_be_bytes());
    bytes.extend(pool.bytes);
    bytes.extend(declarations);
    bytes
}
