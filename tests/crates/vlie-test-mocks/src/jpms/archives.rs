// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! In-memory class files, module archives, and a small JDK, built from bytes
//! so a module check reads the descriptors the test states.

use std::io::{Cursor, Write as _};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::MemoryArchiveSource;
use rustc_hash::FxHashMap;
use vlie_salsa::{JarEntry, VlieDatabase};

/// Public class or member access flag.
pub const PUBLIC: u16 = 0x0001;
/// Private member access flag.
pub const PRIVATE: u16 = 0x0002;
/// Protected member access flag.
pub const PROTECTED: u16 = 0x0004;
/// Static member access flag.
pub const STATIC: u16 = 0x0008;
const INTERFACE: u16 = 0x0200;
/// Abstract class or member access flag.
pub const ABSTRACT: u16 = 0x0400;
const ANNOTATION: u16 = 0x2000;
/// Enum class access flag.
pub const ENUM: u16 = 0x4000;
const MODULE: u16 = 0x8000;

/// The release whose `ct.sym` view the hand-built JDK serves.
const JDK_RELEASE: u16 = 25;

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

    /// A class (7), module (19) or package (20) named by a UTF-8 constant.
    fn named(&mut self, tag: u8, name: &str) -> u16 {
        let [high, low] = self.utf8(name).to_be_bytes();
        self.entry(vec![tag, high, low])
    }

    fn integer(&mut self, value: i32) -> u16 {
        let mut entry = vec![3];
        entry.extend(value.to_be_bytes());
        self.entry(entry)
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

/// One class, interface or annotation interface with the members a signature
/// reads; no member has code.
#[derive(Clone, Copy, Default)]
pub struct ClassFile<'a> {
    /// The internal name, `p/Outer$Inner`.
    pub name: &'a str,
    /// JVM access flags.
    pub access: u16,
    /// An explicit superclass, defaulting to `java/lang/Object`.
    pub superclass: Option<&'a str>,
    /// JVM internal names of implemented interfaces.
    pub interfaces: &'a [&'a str],
    /// `(name, descriptor, access)` of each field.
    pub fields: &'a [(&'a str, &'a str, u16)],
    /// `(name, descriptor, access)` of each method.
    pub methods: &'a [(&'a str, &'a str, u16)],
    /// Whether `@Documented` annotates it.
    pub documented: bool,
    /// The element types of its `@Target`, when it has one.
    pub targets: Option<&'a [&'a str]>,
    /// The access of each member class on the path to this one, which a class
    /// file states in an attribute and not in its own access flags.
    pub nested: &'a [u16],
    /// The class generic signature, when present.
    pub class_signature: Option<&'a str>,
    /// The generic signature of each method that has one, by its name.
    pub signatures: &'a [(&'a str, &'a str)],
}

impl<'a> ClassFile<'a> {
    /// A concrete class of the given JVM internal name.
    pub fn class(name: &'a str) -> Self {
        Self {
            name,
            access: PUBLIC | 0x0020,
            ..Self::default()
        }
    }

    /// An interface of the given JVM internal name.
    pub fn interface(name: &'a str) -> Self {
        Self {
            name,
            access: PUBLIC | INTERFACE | ABSTRACT,
            ..Self::default()
        }
    }

    /// An annotation interface of the given JVM internal name.
    pub fn annotation(name: &'a str) -> Self {
        Self {
            name,
            access: PUBLIC | INTERFACE | ABSTRACT | ANNOTATION,
            interfaces: &["java/lang/annotation/Annotation"],
            ..Self::default()
        }
    }

    /// Sets the declared methods.
    pub fn methods(self, methods: &'a [(&'a str, &'a str, u16)]) -> Self {
        Self { methods, ..self }
    }

    /// Sets the declared fields.
    pub fn fields(self, fields: &'a [(&'a str, &'a str, u16)]) -> Self {
        Self { fields, ..self }
    }

    fn bytes(&self) -> Vec<u8> {
        let mut pool = Pool::default();
        let mut body = Vec::new();
        let this = pool.named(7, self.name);
        let superclass = match self.name {
            "java/lang/Object" => 0,
            _ => pool.named(7, self.superclass.unwrap_or("java/lang/Object")),
        };
        push(&mut body, &[self.access, this, superclass]);
        push(&mut body, &[self.interfaces.len() as u16]);
        for interface in self.interfaces {
            push(&mut body, &[pool.named(7, interface)]);
        }
        for members in [self.fields, self.methods] {
            push(&mut body, &[members.len() as u16]);
            for (name, descriptor, access) in members {
                let signature = self.signatures.iter().find(|(of, _)| of == name);
                let (name, descriptor) = (pool.utf8(name), pool.utf8(descriptor));
                let count = u16::from(signature.is_some());
                push(&mut body, &[*access, name, descriptor, count]);
                if let Some((_, signature)) = signature {
                    let data = pool.utf8(signature).to_be_bytes();
                    attribute(&mut pool, &mut body, "Signature", &data);
                }
            }
        }
        let mut annotations = Vec::new();
        if self.documented {
            let kind = pool.utf8("Ljava/lang/annotation/Documented;");
            push(&mut annotations, &[kind, 0]);
        }
        if let Some(targets) = self.targets {
            let (kind, value) = (
                pool.utf8("Ljava/lang/annotation/Target;"),
                pool.utf8("value"),
            );
            push(&mut annotations, &[kind, 1, value]);
            annotations.push(b'[');
            push(&mut annotations, &[targets.len() as u16]);
            for target in targets {
                annotations.push(b'e');
                let element = pool.utf8("Ljava/lang/annotation/ElementType;");
                push(&mut annotations, &[element, pool.utf8(target)]);
            }
        }
        let count = u16::from(self.documented) + u16::from(self.targets.is_some());
        push(
            &mut body,
            &[u16::from(count > 0)
                + u16::from(!self.nested.is_empty())
                + u16::from(self.class_signature.is_some())],
        );
        if let Some(signature) = self.class_signature {
            let data = pool.utf8(signature).to_be_bytes();
            attribute(&mut pool, &mut body, "Signature", &data);
        }
        if !self.nested.is_empty() {
            let mut data = (self.nested.len() as u16).to_be_bytes().to_vec();
            let ends = self.name.match_indices('$').map(|(at, _)| at);
            let ends: Vec<usize> = ends.chain([self.name.len()]).collect();
            for (pair, access) in ends.windows(2).zip(self.nested) {
                let outer = pool.named(7, &self.name[..pair[0]]);
                let inner = pool.named(7, &self.name[..pair[1]]);
                let simple = pool.utf8(&self.name[pair[0] + 1..pair[1]]);
                push(&mut data, &[inner, outer, simple, *access]);
            }
            attribute(&mut pool, &mut body, "InnerClasses", &data);
        }
        if count > 0 {
            let mut data = count.to_be_bytes().to_vec();
            data.extend(annotations);
            attribute(&mut pool, &mut body, "RuntimeVisibleAnnotations", &data);
        }
        finish(&pool, &body)
    }
}

/// A `module-info` class.
#[derive(Clone, Copy, Default)]
pub struct ModuleInfo<'a> {
    /// The JPMS module name.
    pub name: &'a str,
    /// Each required module, and whether transitively.
    pub requires: &'a [(&'a str, bool)],
    /// Each exported package, and the modules it is exported to.
    pub exports: &'a [(&'a str, &'a [&'a str])],
    /// The `forRemoval` of its `@Deprecated`, when it has one.
    pub deprecated: Option<bool>,
}

impl ModuleInfo<'_> {
    fn bytes(&self) -> Vec<u8> {
        let mut pool = Pool::default();
        let mut body = Vec::new();
        push(
            &mut body,
            &[MODULE, pool.named(7, "module-info"), 0, 0, 0, 0],
        );
        push(&mut body, &[1 + u16::from(self.deprecated.is_some())]);
        let mut module = Vec::new();
        push(&mut module, &[pool.named(19, self.name), 0, 0]);
        push(&mut module, &[self.requires.len() as u16]);
        for (name, transitive) in self.requires {
            let flags = if *transitive { 0x0020 } else { 0 };
            push(&mut module, &[pool.named(19, name), flags, 0]);
        }
        push(&mut module, &[self.exports.len() as u16]);
        for (package, targets) in self.exports {
            let package = pool.named(20, &package.replace('.', "/"));
            push(&mut module, &[package, 0, targets.len() as u16]);
            for target in *targets {
                push(&mut module, &[pool.named(19, target)]);
            }
        }
        push(&mut module, &[0, 0, 0]);
        attribute(&mut pool, &mut body, "Module", &module);
        if let Some(for_removal) = self.deprecated {
            let mut data = Vec::new();
            let (kind, element) = (pool.utf8("Ljava/lang/Deprecated;"), pool.utf8("forRemoval"));
            push(&mut data, &[1, kind, 1, element]);
            data.push(b'Z');
            push(&mut data, &[pool.integer(i32::from(for_removal))]);
            attribute(&mut pool, &mut body, "RuntimeVisibleAnnotations", &data);
        }
        finish(&pool, &body)
    }
}

/// The class file of `body`, which starts at its access flags.
fn finish(pool: &Pool, body: &[u8]) -> Vec<u8> {
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
    push(&mut out, &[pool.indexes.len() as u16 + 1]);
    out.extend(&pool.bytes);
    out.extend(body);
    out
}

/// A classpath pool in its own virtual archive directory.
pub struct Archives {
    dir: PathBuf,
    source: MemoryArchiveSource,
    /// The archive entries installed into the database classpath pool.
    pub entries: Vec<JarEntry>,
}

impl Archives {
    /// An empty fixture archive pool.
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Self {
            dir: PathBuf::from(format!("/vlie-test-archives/{id}")),
            source: MemoryArchiveSource::new(),
            entries: Vec::new(),
        }
    }

    /// The virtual path of a fixture archive relative to its pool.
    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Registers all fixture bytes in the database's archive source.
    pub fn install(&self, db: &mut VlieDatabase) {
        self.source.install(db);
    }

    /// Includes bytes from another fixture pool without editing archive
    /// entries or this pool's base path.
    pub fn include_sources(&mut self, other: &Self) {
        self.source.extend(&other.source);
    }

    /// Adds `name`, an explicit module when `module` is given, else an archive
    /// whose file name alone names a module.
    pub fn jar(
        mut self,
        name: &str,
        module: Option<ModuleInfo<'_>>,
        classes: &[ClassFile<'_>],
    ) -> Self {
        let mut files: Vec<(String, Vec<u8>)> = module
            .iter()
            .map(|module| ("module-info.class".to_string(), module.bytes()))
            .collect();
        files.extend(
            classes
                .iter()
                .map(|class| (format!("{}.class", class.name), class.bytes())),
        );
        let path = self.path(name);
        let entry = self.source.zip(path, archive_bytes(&files));
        self.entries.push(entry);
        self
    }

    /// Adds an exploded module or class directory using its actual class
    /// file bytes, without creating directories on disk.
    pub fn directory(
        mut self,
        name: &str,
        module: Option<ModuleInfo<'_>>,
        classes: &[ClassFile<'_>],
    ) -> Self {
        let files = module
            .into_iter()
            .map(|module| ("module-info.class".to_string(), module.bytes()))
            .chain(
                classes
                    .iter()
                    .map(|class| (format!("{}.class", class.name), class.bytes())),
            );
        let path = self.path(name);
        self.entries.push(self.source.directory(path, files));
        self
    }

    /// Adds a JDK of `modules`, each with the classes it holds.
    pub fn jdk(mut self, modules: &[(ModuleInfo<'_>, &[ClassFile<'_>])]) -> Self {
        let mut files = Vec::new();
        for (module, classes) in modules {
            let dir = format!("P/{}", module.name);
            files.push((format!("{dir}/module-info.sig"), module.bytes()));
            for class in *classes {
                files.push((format!("{dir}/{}.sig", class.name), class.bytes()));
            }
        }
        let path = self.path("ct.sym");
        let entry = self.source.zip(path, archive_bytes(&files));
        self.entries
            .push(JarEntry::at_release(entry.path, entry.hash, JDK_RELEASE));
        self
    }

    /// Adds the JDK most tests read: `java.base`, which exports
    /// `jdk.internal.misc` to `java.sql` alone; `java.sql`, which passes
    /// `java.logging` on; and `jdk.hidden`, which exports nothing, so the
    /// unnamed module doesn't resolve it.
    pub fn standard_jdk(self) -> Self {
        let base = ModuleInfo {
            name: "java.base",
            exports: &[
                ("java.io", &[]),
                ("java.lang", &[]),
                ("java.lang.annotation", &[]),
                ("java.util", &[]),
                ("jdk.internal.misc", &["java.sql"]),
            ],
            ..ModuleInfo::default()
        };
        let sql = ModuleInfo {
            name: "java.sql",
            requires: &[("java.base", false), ("java.logging", true)],
            exports: &[("java.sql", &[])],
            ..ModuleInfo::default()
        };
        let logging = ModuleInfo {
            name: "java.logging",
            requires: &[("java.base", false)],
            exports: &[("java.util.logging", &[])],
            ..ModuleInfo::default()
        };
        let hidden = ModuleInfo {
            name: "jdk.hidden",
            requires: &[("java.base", false)],
            ..ModuleInfo::default()
        };
        self.jdk(&[
            (
                base,
                &[
                    ClassFile::class("java/lang/Object").methods(&[("<init>", "()V", PUBLIC)]),
                    ClassFile::class("java/lang/String"),
                    ClassFile::class("java/lang/Enum"),
                    ClassFile::class("java/lang/Record"),
                    ClassFile::class("java/lang/Exception"),
                    ClassFile::interface("java/io/Serializable"),
                    ClassFile::interface("java/lang/Cloneable"),
                    ClassFile::interface("java/lang/Runnable"),
                    ClassFile {
                        interfaces: &["java/lang/Runnable"],
                        ..ClassFile::class("java/lang/Thread")
                    },
                    ClassFile::annotation("java/lang/Deprecated"),
                    ClassFile::interface("java/lang/annotation/Annotation"),
                    ClassFile::annotation("java/lang/annotation/Documented"),
                    ClassFile::annotation("java/lang/annotation/Target"),
                    ClassFile::class("java/lang/annotation/ElementType"),
                    ClassFile::interface("java/util/List"),
                    ClassFile::class("jdk/internal/misc/Unsafe"),
                ],
            ),
            (
                sql,
                &[
                    ClassFile::interface("java/sql/Connection"),
                    ClassFile::interface("java/sql/Driver"),
                ],
            ),
            (logging, &[ClassFile::class("java/util/logging/Logger")]),
            (hidden, &[ClassFile::class("jdk/hidden/Secret")]),
        ])
    }
}

/// Serializes a fixture ZIP without opening a file.
fn archive_bytes(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in files {
        zip.start_file(name.as_str(), options)
            .unwrap_or_else(|error| panic!("fixture archive entry {name}: {error}"));
        zip.write_all(bytes)
            .unwrap_or_else(|error| panic!("write fixture archive entry {name}: {error}"));
    }
    zip.finish()
        .unwrap_or_else(|error| panic!("finish fixture archive: {error}"))
        .into_inner()
}

impl Default for Archives {
    fn default() -> Self {
        Self::new()
    }
}
