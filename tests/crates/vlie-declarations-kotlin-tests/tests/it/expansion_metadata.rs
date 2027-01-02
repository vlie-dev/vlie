// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin libraries built in memory: class files with a `@kotlin.Metadata`
//! annotation that declares the typealiases a test names.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use vlie_salsa::{ClasspathInput, JarEntry, TestDb};

/// A type of Kotlin metadata, `ProtoBuf.Type`.
#[derive(Clone, Default)]
pub struct Ty {
    /// The field that names the type, with a name the string table holds.
    named: Option<(u64, String)>,
    parameter: Option<u64>,
    args: Vec<(u64, Option<Ty>)>,
    nullable: bool,
    flags: u64,
    flexible_upper_bound: Option<Box<Ty>>,
    outer: Option<Box<Ty>>,
    annotations: Vec<(&'static str, Option<(&'static str, u64)>)>,
}

/// The class `id`, such as `lib/Outer.Inner`.
pub fn class(id: &str) -> Ty {
    Ty {
        named: Some((6, id.to_owned())),
        ..Ty::default()
    }
}

/// The type parameter with the metadata id `id`.
pub fn param(id: u64) -> Ty {
    Ty {
        parameter: Some(id),
        ..Ty::default()
    }
}

/// The type parameter `name`, which metadata may name without an id.
pub fn param_named(name: &str) -> Ty {
    Ty {
        named: Some((9, name.to_owned())),
        ..Ty::default()
    }
}

/// The typealias `id`. kotlinc doesn't write one in an expanded type, but the
/// format has a place for it.
pub fn alias(id: &str) -> Ty {
    Ty {
        named: Some((12, id.to_owned())),
        ..Ty::default()
    }
}

/// A function type of `args`, the result last.
pub fn function(args: &[Ty]) -> Ty {
    let class_id = format!("kotlin/Function{}", args.len() - 1);
    args.iter()
        .fold(class(&class_id), |ty, arg| ty.arg(arg.clone()))
}

impl Ty {
    pub fn arg(mut self, ty: Ty) -> Self {
        self.args.push((2, Some(ty)));
        self
    }

    pub fn arg_out(mut self, ty: Ty) -> Self {
        self.args.push((1, Some(ty)));
        self
    }

    pub fn arg_in(mut self, ty: Ty) -> Self {
        self.args.push((0, Some(ty)));
        self
    }

    pub fn star(mut self) -> Self {
        self.args.push((3, None));
        self
    }

    pub fn nullable(mut self) -> Self {
        self.nullable = true;
        self
    }

    /// `T & Any`.
    pub fn non_null(mut self) -> Self {
        self.flags |= 2;
        self
    }

    pub fn suspend(mut self) -> Self {
        self.flags |= 1;
        self
    }

    /// `T!`.
    pub fn flexible(mut self) -> Self {
        let upper = self.clone().nullable();
        self.flexible_upper_bound = Some(Box::new(upper));
        self
    }

    pub fn outer(mut self, outer: Ty) -> Self {
        self.outer = Some(Box::new(outer));
        self
    }

    /// The first argument after the context parameters is a receiver.
    pub fn extension(mut self) -> Self {
        self.annotations
            .push(("kotlin/ExtensionFunctionType", None));
        self
    }

    /// The first `count` arguments are context parameters.
    pub fn context(mut self, count: u64) -> Self {
        self.annotations
            .push(("kotlin/ContextFunctionTypeParams", Some(("count", count))));
        self
    }

    fn encode(&self, strings: &mut Vec<String>) -> Vec<u8> {
        let mut out = Vec::new();
        if self.flags != 0 {
            number(&mut out, 1, self.flags);
        }
        for (projection, ty) in &self.args {
            let mut arg = Vec::new();
            number(&mut arg, 1, *projection);
            if let Some(ty) = ty {
                message(&mut arg, 2, &ty.encode(strings));
            }
            message(&mut out, 2, &arg);
        }
        if self.nullable {
            number(&mut out, 3, 1);
        }
        if let Some(upper) = &self.flexible_upper_bound {
            message(&mut out, 5, &upper.encode(strings));
        }
        if let Some((field, name)) = &self.named {
            number(&mut out, *field, intern(strings, name));
        }
        if let Some(id) = self.parameter {
            number(&mut out, 7, id);
        }
        if let Some(outer) = &self.outer {
            message(&mut out, 10, &outer.encode(strings));
        }
        for (class, argument) in &self.annotations {
            let mut annotation = Vec::new();
            number(&mut annotation, 1, intern(strings, class));
            if let Some((name, value)) = argument {
                // The kind 3 is an `Int`, whose value is in zigzag form.
                let mut int = Vec::new();
                number(&mut int, 1, 3);
                number(&mut int, 2, value * 2);
                let mut argument = Vec::new();
                number(&mut argument, 1, intern(strings, name));
                message(&mut argument, 2, &int);
                message(&mut annotation, 2, &argument);
            }
            message(&mut out, 100, &annotation);
        }
        out
    }
}

/// A typealias of a library.
#[derive(Clone)]
pub struct Alias {
    name: String,
    params: Vec<(u64, &'static str)>,
    expanded: Option<Ty>,
    underlying: Option<Ty>,
}

impl Alias {
    /// `typealias name<params> = expanded`, each parameter with its id.
    pub fn new(name: &str, params: &[(u64, &'static str)], expanded: Ty) -> Self {
        Self {
            name: name.to_owned(),
            params: params.to_vec(),
            expanded: Some(expanded),
            underlying: None,
        }
    }

    /// An alias without the expanded type that kotlinc writes.
    pub fn unexpanded(name: &str, underlying: Option<Ty>) -> Self {
        Self {
            name: name.to_owned(),
            params: Vec::new(),
            expanded: None,
            underlying,
        }
    }

    fn encode(&self, strings: &mut Vec<String>) -> Vec<u8> {
        let mut out = Vec::new();
        number(&mut out, 2, intern(strings, &self.name));
        for param in &self.params {
            message(&mut out, 3, &encode_parameter(*param, strings));
        }
        for (field, ty) in [(4, &self.underlying), (6, &self.expanded)] {
            if let Some(ty) = ty {
                message(&mut out, field, &ty.encode(strings));
            }
        }
        out
    }
}

/// The class files of a library, by their path.
#[derive(Default)]
pub struct Library {
    files: BTreeMap<String, Vec<u8>>,
}

impl Library {
    pub fn new() -> Self {
        Self::default()
    }

    /// The file facade `path`, such as `lib/AliasesKt`, which declares the
    /// top-level `aliases`.
    pub fn facade(mut self, path: &str, aliases: &[Alias]) -> Self {
        let mut strings = Vec::new();
        let mut package = Vec::new();
        for alias in aliases {
            message(&mut package, 5, &alias.encode(&mut strings));
        }
        let metadata = Metadata {
            kind: 2,
            payload: package,
            strings,
        };
        let bytes = class_file(path, Some(&metadata), None, None);
        self.files.insert(path.to_owned(), bytes);
        self
    }

    /// The class `id`, such as `lib/Outer.Inner`, with the type `params` and
    /// the nested `aliases`. An `inner` class reads the parameters of the class
    /// around it.
    pub fn class(
        mut self,
        id: &str,
        inner: bool,
        params: &[(u64, &'static str)],
        aliases: &[Alias],
    ) -> Self {
        const PUBLIC_FINAL_CLASS: u64 = 6;
        let mut strings = Vec::new();
        let mut class = Vec::new();
        let inner_bit = u64::from(inner) << 9;
        number(&mut class, 1, PUBLIC_FINAL_CLASS | inner_bit);
        number(&mut class, 3, intern(&mut strings, id));
        for param in params {
            message(&mut class, 5, &encode_parameter(*param, &mut strings));
        }
        for alias in aliases {
            message(&mut class, 11, &alias.encode(&mut strings));
        }
        let path = id.replace('.', "$");
        let nested = id.rsplit_once('.').map(|(outer, name)| Nested {
            outer: outer.replace('.', "$"),
            name: name.to_owned(),
            inner,
        });
        let metadata = Metadata {
            kind: 1,
            payload: class,
            strings,
        };
        let bytes = class_file(&path, Some(&metadata), None, nested.as_ref());
        self.files.insert(path, bytes);
        self
    }

    /// The class `path` without Kotlin metadata, with the generic `signature`.
    pub fn unreadable_class(mut self, path: &str, signature: &str) -> Self {
        let bytes = class_file(path, None, Some(signature), None);
        self.files.insert(path.to_owned(), bytes);
        self
    }

    /// Writes the library under `dir` and puts it on the classpath of `db`.
    pub fn install(&self, dir: &Path, db: &mut TestDb) {
        let mut all = Vec::new();
        for (path, bytes) in &self.files {
            let file = dir.join(format!("{path}.class"));
            std::fs::create_dir_all(file.parent().expect("a package")).expect("the package");
            std::fs::write(&file, bytes).expect("the class file");
            all.extend(path.as_bytes());
            all.extend(bytes);
        }
        let hash = xxhash_rust::xxh3::xxh3_128(&all).to_be_bytes();
        let jar = JarEntry::new(dir.to_path_buf(), hash);
        let classpath = ClasspathInput::new(db.db(), Arc::from([jar]));
        db.db_mut().set_classpath(classpath);
    }
}

fn encode_parameter((id, name): (u64, &str), strings: &mut Vec<String>) -> Vec<u8> {
    let mut out = Vec::new();
    number(&mut out, 1, id);
    number(&mut out, 2, intern(strings, name));
    out
}

fn intern(strings: &mut Vec<String>, name: &str) -> u64 {
    let index = strings.iter().position(|s| s == name).unwrap_or_else(|| {
        strings.push(name.to_owned());
        strings.len() - 1
    });
    index as u64
}

fn varint(out: &mut Vec<u8>, mut value: u64) {
    while value >= 0x80 {
        out.push(value as u8 | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn number(out: &mut Vec<u8>, field: u64, value: u64) {
    varint(out, field << 3);
    varint(out, value);
}

fn message(out: &mut Vec<u8>, field: u64, bytes: &[u8]) {
    varint(out, field << 3 | 2);
    varint(out, bytes.len() as u64);
    out.extend(bytes);
}

/// The parts of a `@kotlin.Metadata` annotation.
struct Metadata {
    kind: i32,
    payload: Vec<u8>,
    strings: Vec<String>,
}

/// The place of a nested class, as `InnerClasses` records it.
struct Nested {
    outer: String,
    name: String,
    inner: bool,
}

/// A constant pool under construction.
#[derive(Default)]
struct Pool {
    bytes: Vec<u8>,
    count: u16,
}

impl Pool {
    fn add(&mut self, tag: u8, entry: &[u8]) -> [u8; 2] {
        self.bytes.push(tag);
        self.bytes.extend(entry);
        self.count += 1;
        self.count.to_be_bytes()
    }

    fn utf8(&mut self, bytes: &[u8]) -> [u8; 2] {
        let len = u16::try_from(bytes.len()).expect("a constant that fits");
        let entry = [&len.to_be_bytes()[..], bytes].concat();
        self.add(1, &entry)
    }

    fn class(&mut self, name: &str) -> [u8; 2] {
        let name = self.utf8(name.as_bytes());
        self.add(7, &name)
    }

    fn int(&mut self, value: i32) -> [u8; 2] {
        self.add(3, &value.to_be_bytes())
    }
}

/// The longest run of metadata bytes whose modified UTF-8 form fits a constant.
const METADATA_CHUNK: usize = 30_000;

/// The value of the `RuntimeVisibleAnnotations` attribute that holds `metadata`.
fn metadata_annotation(pool: &mut Pool, metadata: &Metadata) -> Vec<u8> {
    // An empty string table message: each name is at its own index of `d2`.
    let data = [&[0][..], &metadata.payload].concat();
    let mut d1 = vec![];
    for (index, chunk) in data.chunks(METADATA_CHUNK).enumerate() {
        // A leading NUL marks the form that keeps each byte in one character.
        let marker: &[u8] = if index == 0 { &[0] } else { &[] };
        let text: Vec<u8> = marker
            .iter()
            .chain(chunk)
            .flat_map(|&byte| match byte {
                1..0x80 => vec![byte],
                _ => vec![0xC0 | byte >> 6, 0x80 | byte & 0x3F],
            })
            .collect();
        d1.push(pool.utf8(&text));
    }
    let d2: Vec<[u8; 2]> = metadata
        .strings
        .iter()
        .map(|s| pool.utf8(s.as_bytes()))
        .collect();
    let array = |values: &[[u8; 2]], tag: u8| {
        let mut out = vec![b'['];
        out.extend((values.len() as u16).to_be_bytes());
        for value in values {
            out.push(tag);
            out.extend(value);
        }
        out
    };
    let version = [2, 0, 0].map(|part| pool.int(part));
    let kind = pool.int(metadata.kind);
    let elements: [(&str, Vec<u8>); 4] = [
        ("k", [&b"I"[..], &kind].concat()),
        ("mv", array(&version, b'I')),
        ("d1", array(&d1, b's')),
        ("d2", array(&d2, b's')),
    ];
    let mut annotation = vec![0, 1];
    annotation.extend(pool.utf8(b"Lkotlin/Metadata;"));
    annotation.extend((elements.len() as u16).to_be_bytes());
    for (name, value) in elements {
        annotation.extend(pool.utf8(name.as_bytes()));
        annotation.extend(value);
    }
    annotation
}

fn class_file(
    path: &str,
    metadata: Option<&Metadata>,
    signature: Option<&str>,
    nested: Option<&Nested>,
) -> Vec<u8> {
    let mut pool = Pool::default();
    let this = pool.class(path);
    let object = pool.class("java/lang/Object");
    let mut attributes = Vec::new();
    if let Some(metadata) = metadata {
        let annotation = metadata_annotation(&mut pool, metadata);
        attributes.push((pool.utf8(b"RuntimeVisibleAnnotations"), annotation));
    }
    if let Some(signature) = signature {
        let value = pool.utf8(signature.as_bytes()).to_vec();
        attributes.push((pool.utf8(b"Signature"), value));
    }
    if let Some(nested) = nested {
        const PUBLIC: u16 = 1;
        const STATIC: u16 = 8;
        let mut entry = vec![0, 1];
        entry.extend(this);
        entry.extend(pool.class(&nested.outer));
        entry.extend(pool.utf8(nested.name.as_bytes()));
        let flags = if nested.inner {
            PUBLIC
        } else {
            PUBLIC | STATIC
        };
        entry.extend(flags.to_be_bytes());
        attributes.push((pool.utf8(b"InnerClasses"), entry));
    }

    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 52];
    out.extend((pool.count + 1).to_be_bytes());
    out.extend(&pool.bytes);
    // A public final class with no interface, field or method.
    out.extend([0, 0x31]);
    out.extend(this);
    out.extend(object);
    out.extend([0; 6]);
    out.extend((attributes.len() as u16).to_be_bytes());
    for (name, bytes) in attributes {
        out.extend(name);
        out.extend((bytes.len() as u32).to_be_bytes());
        out.extend(bytes);
    }
    out
}
