// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the hierarchy and receiver tests share.

use std::io::Write;
use std::sync::Arc;

use parking_lot::Mutex;
use smol_str::SmolStr;
use vlie_declaration_index::{ClassViewKey, DirectSupertypes};
use vlie_declaration_resolution::{direct_supertypes_in, file_import_map};
use vlie_hir_queries::{AnonymousClassInfo, FunctionLoc, InnerClass};
use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{Db, FileId, SourceFile, TestDb, TypeId};

/// The top-level class `package.name`.
pub fn ty<'db>(db: &'db dyn Db, package: &str, name: &str) -> TypeId<'db> {
    vlie_declaration_index::resolve_type_id(db, package, name)
        .unwrap_or_else(|| panic!("missing test declaration {package}.{name}"))
}

/// The class a dotted path names, its package the leading lowercase names.
pub fn class<'db>(db: &'db dyn Db, path: &str) -> TypeId<'db> {
    let segments: Vec<&str> = path.split('.').collect();
    let top = segments
        .iter()
        .position(|segment| !segment.starts_with(|c: char| c.is_ascii_lowercase()))
        .expect("a class name");
    let outer = ty(db, &segments[..top].join("."), segments[top]);
    segments[top + 1..].iter().fold(outer, |owner, name| {
        vlie_declaration_index::declared_nested_type_id(db, owner, name)
            .unwrap_or_else(|| panic!("missing member type {name} of {path}"))
    })
}

/// The qualified name of `class`, or `-` for none.
pub fn shown(db: &dyn Db, class: Option<TypeId<'_>>) -> String {
    class.map_or_else(|| "-".to_owned(), |class| class.fqn(db).display())
}

/// The supertypes of `class` as `view` reads them, in one line: the
/// superclass, then the interfaces, and `?` at the end when a written one did
/// not resolve.
pub fn supertypes_line<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    class: TypeId<'db>,
) -> String {
    let DirectSupertypes {
        superclass,
        interfaces,
        complete,
    } = direct_supertypes_in(db, view, class);
    let mut line = shown(db, superclass);
    for &interface in interfaces.iter() {
        line.push(' ');
        line.push_str(&shown(db, Some(interface)));
    }
    if !complete {
        line.push_str(" ?");
    }
    line
}

/// [`supertypes_line`] in the view of `class`'s own file.
pub fn own_supertypes_line<'db>(db: &'db dyn Db, file: FileId, class: TypeId<'db>) -> String {
    supertypes_line(db, ClassViewKey::of_file(db, file).declared(), class)
}

/// The type a dotted name writes, without type arguments.
pub fn written(path: &str) -> TypeRef {
    let mut segments: Vec<Name> = path.split('.').map(Name::new).collect();
    let name = segments.pop().expect("a name");
    TypeRef::named(segments, name)
}

/// Every body of `file`.
fn bodies<'db>(db: &'db dyn Db, file: SourceFile) -> Vec<FunctionLoc<'db>> {
    let mut all = vlie_hir_queries::file_functions(db, file);
    all.extend(vlie_hir_queries::file_field_initializers(db, file));
    all
}

/// The class `name` a body of `file` declares.
pub fn local<'db>(db: &'db dyn Db, file: SourceFile, name: &str) -> TypeId<'db> {
    bodies(db, file)
        .into_iter()
        .find_map(|func| {
            let body = &vlie_hir_queries::function_body(db, func).body;
            let index = body
                .local_classes
                .iter()
                .position(|info| info.name == name)?;
            vlie_hir_queries::local_class_type_id(db, body, func, index as u32)
        })
        .unwrap_or_else(|| panic!("missing local class {name}"))
}

/// The first anonymous class of `file` that `pick` accepts.
#[track_caller]
pub fn anonymous<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    pick: impl Fn(&AnonymousClassInfo) -> bool,
) -> TypeId<'db> {
    bodies(db, file)
        .into_iter()
        .find_map(|func| {
            let body = &vlie_hir_queries::function_body(db, func).body;
            let index = body.anonymous_classes.iter().position(&pick)?;
            Some(vlie_hir_queries::anonymous_class_type_id(
                db,
                func,
                index as u32,
            ))
        })
        .expect("an anonymous class")
}

/// The method `name` of the local class `class` declared in `file`.
pub fn local_method<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    class: &str,
    name: &str,
) -> FunctionLoc<'db> {
    bodies(db, file)
        .into_iter()
        .find(|&func| {
            let Some(InnerClass::Local(class_index)) = func.inner_class(db) else {
                return false;
            };
            let Some(method) = func.inner_method_index(db) else {
                return false;
            };
            let parent = &vlie_hir_queries::function_body(db, func.parent(db)).body;
            let info = &parent.local_classes[class_index as usize];
            info.name == class && info.methods[method as usize].name == name
        })
        .unwrap_or_else(|| panic!("missing method {class}.{name}"))
}

/// What `ty` names in the code of the class at `path` in `file`, whose import
/// map resolves what no class around it binds.
pub fn named_in_class(db: &dyn Db, file: SourceFile, path: &[&str], ty: &str) -> String {
    let path: Vec<SmolStr> = path.iter().map(SmolStr::new).collect();
    let imports = file_import_map(db, file);
    shown(
        db,
        vlie_declaration_resolution::resolve_type_ref_to_id_in_class_scope(
            db,
            &imports,
            &written(ty),
            &path,
        ),
    )
}

/// A database that records the queries it runs, and how to read the record.
pub struct Recorded {
    pub db: TestDb,
    runs: Arc<Mutex<Option<Vec<String>>>>,
}

impl Recorded {
    pub fn new() -> Self {
        let runs = Arc::new(Mutex::new(Some(Vec::new())));
        Self {
            db: TestDb::with_logs(Arc::clone(&runs)),
            runs,
        }
    }

    /// How often the query `name` ran since the last call.
    pub fn runs_of(&self, name: &str) -> usize {
        let call = format!("{name}(");
        let runs = self.runs.lock().replace(Vec::new()).unwrap_or_default();
        runs.iter().filter(|run| run.contains(&call)).count()
    }
}

/// The name a member or top-level declaration has.
fn member_name(member: &vlie_item_tree::MemberItem) -> Option<&Name> {
    match member {
        vlie_item_tree::MemberItem::Method(method) => Some(&method.name),
        vlie_item_tree::MemberItem::Property(property) => Some(&property.name),
        vlie_item_tree::MemberItem::Field(field) => Some(&field.name),
        _ => None,
    }
}

/// The body of `file` that belongs to the function or property `name`,
/// wherever `file` declares it.
pub fn body_of<'db>(db: &'db dyn Db, file: SourceFile, name: &str) -> FunctionLoc<'db> {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    bodies(db, file)
        .into_iter()
        .find(|&func| {
            if func.inner_step(db).is_some() {
                return vlie_hir_queries::inner_method_member(db, func)
                    .and_then(|(class, index)| {
                        let members = vlie_hir_queries::local_or_anon_members(db, class)?;
                        Some(member_name(members.get(index as usize)?)? == &Name::new(name))
                    })
                    .unwrap_or(false);
            }
            func.function_item(db, tree)
                .is_some_and(|f| f.name.as_str() == name)
                || func
                    .property_item(db, tree)
                    .is_some_and(|p| p.name.as_str() == name)
        })
        .unwrap_or_else(|| panic!("missing body of {name}"))
}

/// The static receivers of the body of `name` in `file`, innermost first,
/// each with `ext` or `this` for its kind.
pub fn receivers_line(db: &dyn Db, file: SourceFile, name: &str) -> String {
    let func = body_of(db, file, name);
    let receivers = vlie_declaration_resolution::receivers::compute_static_receivers(
        db,
        &file_import_map(db, file),
        func,
    );
    receivers_shown(db, receivers.iter())
}

/// The kind and the class of each of `receivers`.
pub fn receivers_shown<'a, 'db: 'a>(
    db: &'db dyn Db,
    receivers: impl Iterator<Item = &'a vlie_hir_queries::ImplicitReceiver<'db>>,
) -> String {
    receivers
        .map(|receiver| {
            let kind = match receiver.kind {
                vlie_hir_queries::ImplicitReceiverKind::Extension => "ext",
                _ => "this",
            };
            format!("{kind} {}", shown(db, Some(receiver.type_id)))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What a class file the tests write states.
#[derive(Copy, Clone)]
pub struct ClassFile<'a> {
    /// The binary name, such as `p/Outer$In`.
    pub name: &'a str,
    /// The access flags (JVMS 4.1-B).
    pub access: u16,
    pub superclass: &'a str,
    pub interfaces: &'a [&'a str],
    /// The binary names of its runtime-visible annotations.
    pub annotations: &'a [&'a str],
    /// The class it is a member of and its name there (JVMS 4.7.6).
    pub outer: Option<(&'a str, &'a str)>,
}

impl<'a> ClassFile<'a> {
    /// A public class that extends `Object`.
    pub fn class(name: &'a str) -> Self {
        Self {
            name,
            access: 0x0021,
            superclass: "java/lang/Object",
            interfaces: &[],
            annotations: &[],
            outer: None,
        }
    }

    /// A public annotation interface.
    pub fn annotation(name: &'a str) -> Self {
        Self {
            access: 0x2601,
            interfaces: &["java/lang/annotation/Annotation"],
            ..Self::class(name)
        }
    }

    fn bytes(self, archive: &[Self]) -> Vec<u8> {
        let mut pool = ConstantPool::default();
        let this = pool.class(self.name);
        let superclass = pool.class(self.superclass);
        let interfaces: Vec<u16> = self
            .interfaces
            .iter()
            .map(|name| pool.class(name))
            .collect();
        let mut attributes: Vec<(u16, Vec<u8>)> = Vec::new();
        if !self.annotations.is_empty() {
            // JVMS 4.7.16: a count, then the type of each annotation with no
            // element values.
            let mut info = (self.annotations.len() as u16).to_be_bytes().to_vec();
            for annotation in self.annotations {
                let descriptor = pool.utf8(&format!("L{annotation};"));
                info.extend(descriptor.to_be_bytes());
                info.extend([0, 0]);
            }
            attributes.push((pool.utf8("RuntimeVisibleAnnotations"), info));
        }
        // JVMS 4.7.6: the class and every member class around it.
        let mut around = Vec::new();
        let mut member = Some(self);
        while let Some(class) = member
            && let Some((outer, simple)) = class.outer
        {
            around.push([
                pool.class(class.name),
                pool.class(outer),
                pool.utf8(simple),
                class.access | 0x0008,
            ]);
            member = archive.iter().copied().find(|class| class.name == outer);
        }
        if !around.is_empty() {
            let mut info = (around.len() as u16).to_be_bytes().to_vec();
            info.extend(
                around
                    .iter()
                    .flatten()
                    .flat_map(|value| value.to_be_bytes()),
            );
            attributes.push((pool.utf8("InnerClasses"), info));
        }
        let mut out = vec![0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 52];
        out.extend((pool.entries.len() as u16 + 1).to_be_bytes());
        out.extend(pool.entries.concat());
        let header = [self.access, this, superclass, interfaces.len() as u16];
        for value in header.iter().chain(&interfaces) {
            out.extend(value.to_be_bytes());
        }
        // No fields and no methods.
        out.extend([0, 0, 0, 0]);
        out.extend((attributes.len() as u16).to_be_bytes());
        for (name, info) in attributes {
            out.extend(name.to_be_bytes());
            out.extend((info.len() as u32).to_be_bytes());
            out.extend(info);
        }
        out
    }
}

/// The constants of a class file, each written once per use.
#[derive(Default)]
struct ConstantPool {
    entries: Vec<Vec<u8>>,
}

impl ConstantPool {
    fn push(&mut self, entry: Vec<u8>) -> u16 {
        self.entries.push(entry);
        self.entries.len() as u16
    }

    fn utf8(&mut self, text: &str) -> u16 {
        let mut entry = vec![1];
        entry.extend((text.len() as u16).to_be_bytes());
        entry.extend(text.as_bytes());
        self.push(entry)
    }

    fn class(&mut self, name: &str) -> u16 {
        let name = self.utf8(name);
        let mut entry = vec![7];
        entry.extend(name.to_be_bytes());
        self.push(entry)
    }
}

/// An archive at `path` of `classes`.
pub fn jar_of(path: &std::path::Path, classes: &[ClassFile<'_>]) -> vlie_salsa::JarEntry {
    let mut jar = zip::ZipWriter::new(std::fs::File::create(path).expect("a new archive"));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for class in classes {
        jar.start_file(format!("{}.class", class.name), options)
            .expect("a new entry");
        jar.write_all(&class.bytes(classes)).expect("written bytes");
    }
    jar.finish().expect("a finished archive");
    let hash = *vlie_runtime::hash_archive(path)
        .expect("a readable archive")
        .as_bytes();
    vlie_salsa::JarEntry::new(path.to_path_buf(), hash)
}
