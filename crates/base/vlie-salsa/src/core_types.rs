// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Core semantic types without dependencies on interned structs.
//! These types are the foundation for the DeclProvider layer.

use std::sync::Arc;

use smol_str::SmolStr;

use crate::FileId;

/// A JVM type's fully-qualified name, split into its dot-separated package
/// and nested class segments (outermost first).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FqName {
    /// Dot-separated package name, or empty for the unnamed (default) package.
    pub package: SmolStr,
    /// Class segments inside `package`, outermost first (e.g. `["Map", "Entry"]`).
    pub class_path: Box<[SmolStr]>,
}

impl FqName {
    /// Creates an [`FqName`] from owned package and class-path segments.
    pub fn new(package: SmolStr, class_path: Box<[SmolStr]>) -> Self {
        Self {
            package,
            class_path,
        }
    }

    /// Returns an empty [`FqName`] with no package and no class segments.
    pub fn empty() -> Self {
        Self {
            package: SmolStr::new_inline(""),
            class_path: Box::new([]),
        }
    }

    /// Creates an [`FqName`] from borrowed package and class-path segments.
    pub fn from_segments(package: &str, segments: &[&str]) -> Self {
        // `SmolStr::new` (not `new_inline`) — a package or class-name segment can
        // exceed the 23-byte inline cap (e.g. a long identifier), and
        // `new_inline` panics past it, whereas `new` inlines short strings and
        // heap-allocates longer ones.
        let package = SmolStr::new(package);
        let class_path: Box<[SmolStr]> = segments.iter().map(SmolStr::new).collect();
        Self {
            package,
            class_path,
        }
    }

    /// Formats the name as a dot-separated qualified string, omitting the
    /// package separator when the package is empty.
    pub fn display(&self) -> String {
        if self.class_path.is_empty() {
            self.package.as_str().to_string()
        } else if self.package.is_empty() {
            self.class_path.join(".")
        } else {
            format!("{}.{}", self.package, self.class_path.join("."))
        }
    }
}

/// A class declared inside a body, by its index in that body.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InnerClass {
    /// An index into the body's anonymous classes, in document order.
    Anonymous(u32),
    /// An index into the body's local classes, in document order.
    Local(u32),
}

/// A member of a class declared inside a body that is a body of its own.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum InnerMember {
    /// A method or constructor, by its document-order position among the
    /// class's methods and constructors.
    Method(u32),
    /// A field's initializer, by the field's document-order position among
    /// the variables the class's field declarations declare.
    Field(u32),
    /// An initializer block, by its document-order position among the
    /// class's initializer blocks.
    Initializer(u32),
    /// The default constructor of a local class that declares no
    /// constructor (JLS 8.8.9), whose body is the one `super()` call.
    DefaultConstructor,
    /// The initialization of a Kotlin class or object expression, as
    /// [`BodyOwner::ClassInit`] is of a class outside a body.
    ClassInit,
    /// The initializer or delegate of a Kotlin property, by its
    /// document-order position among the class body's properties.
    Property(u32),
    /// An accessor with a body of the Kotlin property at that position.
    Accessor {
        /// The property's position.
        property: u32,
        /// Whether it is the setter.
        setter: bool,
    },
    /// The values of the annotations on what the class declares that is no
    /// body of its own: a Kotlin primary constructor and property, a Java
    /// record component and enum constant.
    Annotations,
}

/// What a body the item tree addresses belongs to, within the class or
/// top-level function its location names. `vlie-hir-queries`'s `FunctionLoc` and
/// the [`DeclOrigin`] of a class declared inside a body both carry it, so it
/// lives here, below both.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum BodyOwner {
    /// A Kotlin script's executable top-level statements.
    Script,
    /// Member `index` of the class: a method, a constructor, a field's or an
    /// enum constant's initializer or an initializer block. A top-level
    /// function is member 0 of itself.
    Member(u32),
    /// A Java class's implicit default constructor (JLS 8.8.9), which no
    /// member declares. It has an owner of its own because the index one
    /// past the class's last member is where a processor plugin appends its
    /// first member (ADR-0687).
    DefaultConstructor,
    /// The annotation element values of the declarations [`Annotated`]
    /// names (ADR-0766).
    Annotations(Annotated),
    /// The initialization of a Kotlin class: its property initializers,
    /// property delegates and `init` blocks, in source order, with the
    /// primary constructor's parameters as the body's parameters. No member
    /// declares it, so it has an owner of its own and its address never
    /// names a member's body.
    ClassInit,
    /// An accessor with a body of the Kotlin property that is member
    /// `property` of the class. The property's own initializer or delegate is
    /// the body of the member. A top-level property is member 0 of itself.
    Accessor {
        /// The property's member index.
        property: u32,
        /// Whether it is the setter.
        setter: bool,
    },
}

/// The declarations whose annotations an annotation body holds (ADR-0766).
/// The body's location is the class whose scope resolves their element
/// values, or the file's own scope, which names no class.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Annotated {
    /// Member `index` of the class, with its parameters' annotations and an
    /// annotation interface element's default value; in the file's scope,
    /// top-level declaration `index`, a Java type or any Kotlin item. A
    /// type's own annotations resolve in the scope around it (JLS 6.3), so a
    /// member type's are a member's.
    Member(u32),
    /// The components a record's header declares, in the record's scope.
    RecordComponents,
    /// The Java package declaration's or the Kotlin file's own (`@file:`),
    /// in the file's scope.
    Package,
}

/// One step from a body into a class it declares and a member of that class
/// whose body is the next one.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct InnerStep {
    /// The class the body declares.
    pub class: InnerClass,
    /// The member of `class` whose body the step reaches.
    pub member: InnerMember,
}

/// The body-relative address of a compiler-plugin-produced schema.
/// The HIR crate reconstructs its function location from these fields.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SchemaLocation {
    /// The file containing the producing body.
    pub file: FileId,
    /// The body's top-level item, if any.
    pub top_level: Option<u32>,
    /// The path of nested item-tree declarations.
    pub nesting: Box<[u32]>,
    /// The body owner within the item.
    pub owner: BodyOwner,
    /// The path of classes and members declared inside bodies.
    pub inner: Box<[InnerStep]>,
    /// The producing call's occurrence index in the body's expression arena.
    pub call: u32,
}

/// Where a type or method type-parameter owner is declared.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DeclOrigin {
    Source(FileId),
    /// A class read from class files, named by its binary name alone: one
    /// type in every compilation, whichever archive or platform each reads
    /// it from, as a name means one class to each javac compilation
    /// (ADR-0571). Which copy describes it is the looking compilation's.
    Bytecode,
    /// An anonymous class or Kotlin object-literal expression.
    ///
    /// Stored as flattened primitives rather than a `vlie-hir-queries` `FunctionLoc`/
    /// `ItemLoc` — `vlie-salsa` sits below `vlie-hir-queries`/`vlie-def` in the
    /// architecture and must not depend on either. The owning crate
    /// reconstructs its own location type from these fields.
    ///
    /// `anon_index` is the occurrence index among anonymous classes declared
    /// within the one body identified by `(file, top_level, nesting, owner)`,
    /// in document order. Scoping it to the enclosing body (rather than the
    /// whole file) means editing an unrelated function never perturbs this
    /// index. `top_level` is `None`, and `nesting` empty, for a body in the
    /// file's own scope, which names no class.
    ///
    /// `inner` is the path from that member's body to the body that declares
    /// the class, through the classes declared inside bodies and the members
    /// of theirs that are bodies, empty for the member's body itself. Each
    /// body numbers its classes from 0, so without it an anonymous class
    /// created inside an anonymous class's method shared the enclosing one's
    /// identity.
    Anonymous {
        file: FileId,
        top_level: Option<u32>,
        nesting: Box<[u32]>,
        owner: BodyOwner,
        inner: Box<[InnerStep]>,
        anon_index: u32,
    },
    /// A named local class (`class Foo { ... }` inside a Java method body).
    ///
    /// Same rationale as [`DeclOrigin::Anonymous`] for flattened primitives;
    /// `local_index` is the occurrence index among local classes declared
    /// within the one body identified by `(file, top_level, nesting, owner)`
    /// and `inner`, in document order; `inner` is the anonymous one's.
    Local {
        file: FileId,
        top_level: Option<u32>,
        nesting: Box<[u32]>,
        owner: BodyOwner,
        inner: Box<[InnerStep]>,
        local_index: u32,
    },
    /// The type parameters of one method or function, as the owner of
    /// `TypeKind::TypeParam` inside that function's own body.
    ///
    /// Same flattened-location rationale as [`DeclOrigin::Anonymous`]:
    /// `(file, top_level, nesting, member_index)` identify the declaring
    /// function, with `nesting` empty and `member_index` 0 for a top-level
    /// function. Keyed by location rather than by the function's name, so two
    /// same-named generic methods in different classes no longer share one
    /// owner, and `type_decl` can hand back the function's declared bounds.
    MethodTypeParams {
        file: FileId,
        top_level: u32,
        nesting: Box<[u32]>,
        member_index: u32,
    },
    /// The type parameters of one classfile method: the bytecode counterpart
    /// of [`DeclOrigin::MethodTypeParams`], keyed by the copy of the declaring
    /// class that listed the method, its archive's classpath position and its
    /// path there, and the method's member index, which counts that copy's
    /// members (ADR-0571).
    BytecodeMethodTypeParams {
        jar_index: u32,
        class_path: SmolStr,
        member_index: u32,
    },
    /// The type parameters of one method or constructor of a class declared
    /// inside a body: `class_origin` is the class's own origin, a
    /// [`DeclOrigin::Local`] or [`DeclOrigin::Anonymous`], and `member_index`
    /// counts the members the class declares, in the order the item tree's
    /// collector reads them (ADR-0651). The counterpart of
    /// [`DeclOrigin::MethodTypeParams`] for a class the item tree never
    /// reaches.
    InnerMethodTypeParams {
        class_origin: Box<DeclOrigin>,
        member_index: u32,
    },
    /// The schema a Kotlin compiler plugin constructs at a source expression.
    /// Its producing call and ordered column names determine member identity;
    /// the element types are arguments of the schema type.
    Schema {
        /// The producing call's position-independent address.
        location: SchemaLocation,
        /// The schema's column names, in declaration order.
        columns: Arc<[SmolStr]>,
    },
    Error,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fq_name_display_omits_leading_dot_for_default_package() {
        assert_eq!(FqName::from_segments("", &["Foo"]).display(), "Foo");
        assert_eq!(
            FqName::from_segments("", &["Outer", "Inner"]).display(),
            "Outer.Inner"
        );
        assert_eq!(
            FqName::from_segments("java.util", &["Map", "Entry"]).display(),
            "java.util.Map.Entry"
        );
        assert_eq!(
            FqName::from_segments("java.lang", &[]).display(),
            "java.lang"
        );
        assert_eq!(FqName::empty().display(), "");
    }

    #[test]
    fn fq_name_handles_long_segments_and_decl_origin_distinguishes_variants() {
        let long_pkg = "com.example.very_long_package_name_exceeding_inline_cap";
        let long_cls = "VeryLongClassNameExceedingTwentyThreeBytes";
        let fqn = FqName::from_segments(long_pkg, &[long_cls, "Nested"]);
        assert_eq!(fqn.package, long_pkg);
        assert_eq!(fqn.class_path.len(), 2);
        assert_eq!(fqn.display(), format!("{long_pkg}.{long_cls}.Nested"));
        assert_eq!(
            FqName::new(SmolStr::new(long_pkg), fqn.class_path.clone()),
            fqn
        );

        let f0 = FileId::new(0);
        let anon = DeclOrigin::Anonymous {
            file: f0,
            top_level: Some(0),
            nesting: Box::new([1]),
            owner: BodyOwner::Member(0),
            inner: Box::new([InnerStep {
                class: InnerClass::Anonymous(0),
                member: InnerMember::Method(0),
            }]),
            anon_index: 0,
        };
        let local = DeclOrigin::Local {
            file: f0,
            top_level: Some(0),
            nesting: Box::new([1]),
            owner: BodyOwner::Annotations(Annotated::Package),
            inner: Box::new([]),
            local_index: 0,
        };
        assert_ne!(anon, local);
        assert_ne!(DeclOrigin::Bytecode, DeclOrigin::Error);
    }
}
