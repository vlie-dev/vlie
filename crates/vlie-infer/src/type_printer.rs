// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_salsa::Db;
use vlie_types::{Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// One part of a printed type: its text, and the class or alias the text
/// names, so an editor can link `Helper` in `Map<String, Helper>` to its
/// declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypePart<'db> {
    /// The text.
    pub text: String,
    /// The class or alias it names, or `None` for punctuation, keywords,
    /// primitives and type parameters.
    pub names: Option<vlie_salsa::TypeId<'db>>,
}

/// The parts a printer writes, with adjacent unnamed text joined.
#[derive(Default)]
struct Parts<'db> {
    parts: Vec<TypePart<'db>>,
}

impl<'db> Parts<'db> {
    fn text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        match self.parts.last_mut() {
            Some(last) if last.names.is_none() => last.text.push_str(text),
            _ => self.parts.push(TypePart {
                text: text.to_owned(),
                names: None,
            }),
        }
    }

    fn named(&mut self, text: String, names: vlie_salsa::TypeId<'db>) {
        self.parts.push(TypePart {
            text,
            names: Some(names),
        });
    }

    fn joined(self) -> String {
        self.parts.into_iter().map(|part| part.text).collect()
    }
}

/// Converts interned [`Type`] values to human-readable strings.
///
/// Supports Kotlin-style and Java-style display conventions, configurable
/// truncation depth, and short vs fully-qualified names.
pub struct TypePrinter<'db> {
    db: &'db dyn Db,
    max_depth: usize,
    use_kotlin_style: bool,
    use_short_names: bool,
}

impl<'db> TypePrinter<'db> {
    pub fn new(db: &'db dyn Db) -> Self {
        TypePrinter {
            db,
            max_depth: 3,
            use_kotlin_style: true,
            use_short_names: true,
        }
    }

    pub fn with_max_depth(mut self, depth: usize) -> Self {
        self.max_depth = depth;
        self
    }

    pub fn with_kotlin_style(mut self, yes: bool) -> Self {
        self.use_kotlin_style = yes;
        self
    }

    pub fn with_short_names(mut self, yes: bool) -> Self {
        self.use_short_names = yes;
        self
    }

    /// Render a type to its human-readable string form.
    pub fn display_type(&self, ty: Type<'db>) -> String {
        self.display_parts(ty)
            .into_iter()
            .map(|part| part.text)
            .collect()
    }

    /// Render a type as its parts, each naming the class or alias it shows,
    /// which together read as [`Self::display_type`] does.
    pub fn display_parts(&self, ty: Type<'db>) -> Vec<TypePart<'db>> {
        let mut out = Parts::default();
        self.write_type(&mut out, ty, 0);
        out.parts
    }

    /// Render a type argument to its human-readable string form.
    pub fn display_type_arg(&self, arg: &TypeArg<'db>) -> String {
        let mut out = Parts::default();
        self.write_type_arg(&mut out, arg, 0);
        out.joined()
    }

    // ── internal helpers ─────────────────────────────────────────────

    fn write_type(&self, out: &mut Parts<'db>, ty: Type<'db>, depth: usize) {
        if depth >= self.max_depth {
            out.text("...");
            return;
        }
        let kind = ty.kind(self.db);
        let nullability = ty.nullability(self.db);
        // Nullability markers (`!`/`?`) are Kotlin surface syntax; Java has no
        // such annotations, so Java-style output omits them.
        let suffix = if self.use_kotlin_style {
            nullability_suffix(nullability)
        } else {
            ""
        };
        // Function and Intersection kinds need outer parens when a nullability
        // suffix is present, otherwise `(A) -> B?` reads as nullable-return and
        // `A & B?` reads as intersection-with-nullable-B.
        let parenthesized = !suffix.is_empty()
            && matches!(kind, TypeKind::Function { .. } | TypeKind::Intersection(_));
        if parenthesized {
            out.text("(");
        }
        self.write_kind(out, kind, depth);
        if parenthesized {
            out.text(")");
        }
        out.text(suffix);
    }

    fn write_kind(&self, out: &mut Parts<'db>, kind: &TypeKind<'db>, depth: usize) {
        match kind {
            TypeKind::Error => out.text("<error>"),
            TypeKind::Never => out.text(if self.use_kotlin_style {
                "Nothing"
            } else {
                "<never>"
            }),
            TypeKind::Unit => out.text(if self.use_kotlin_style {
                "Unit"
            } else {
                "void"
            }),
            TypeKind::Primitive(p) => out.text(&self.display_primitive(*p)),
            TypeKind::Applied {
                base,
                args,
                outer: Some(outer),
            } => {
                // An inner class with its enclosing type, as javac writes it:
                // `Outer<String>.Inner<Integer>`.
                let simple = base
                    .fqn(self.db)
                    .class_path
                    .last()
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                self.write_type(out, *outer, depth + 1);
                out.text(".");
                out.named(simple, *base);
                self.write_type_args(out, args, depth);
            }
            TypeKind::Applied { base, args, .. } => {
                out.named(self.display_class_id(*base), *base);
                self.write_type_args(out, args, depth);
            }
            TypeKind::Array(elem) => {
                if self.use_kotlin_style {
                    out.text("Array<");
                    self.write_type(out, *elem, depth + 1);
                    out.text(">");
                } else {
                    self.write_type(out, *elem, depth + 1);
                    out.text("[]");
                }
            }
            TypeKind::Function {
                receiver,
                params,
                ret,
                suspend,
            } => self.write_function(out, receiver.as_ref(), params, *ret, *suspend, depth),
            TypeKind::TypeParam { owner, index } => {
                out.text(&self.display_type_param(*owner, *index));
            }
            TypeKind::Intersection(parts) => {
                for (n, part) in parts.iter().enumerate() {
                    if n > 0 {
                        out.text(" & ");
                    }
                    self.write_type(out, *part, depth + 1);
                }
            }
            TypeKind::Flexible { lower, upper: _ } => {
                // `lower` is one level down; stop here when that level is past
                // the cap rather than let a leaf kind render beyond it.
                if depth + 1 >= self.max_depth {
                    out.text("...");
                } else {
                    self.write_kind(out, lower.kind(self.db), depth + 1);
                }
            }
            TypeKind::Alias {
                alias_id,
                expansion: _,
            } => out.named(self.display_type_id(*alias_id), *alias_id),
            TypeKind::InferVar { .. } => out.text("<postponed>"),
            TypeKind::Captured { upper, lower, .. } => match lower {
                Some(lower) => {
                    out.text("capture of ? super ");
                    self.write_type(out, *lower, depth + 1);
                }
                None if upper.is_bare(self.db, vlie_salsa::WellKnownType::JavaLangObject) => {
                    out.text("capture of ?");
                }
                None => {
                    out.text("capture of ? extends ");
                    self.write_type(out, *upper, depth + 1);
                }
            },
        }
    }

    fn display_primitive(&self, p: PrimitiveType) -> String {
        if self.use_kotlin_style {
            match p {
                PrimitiveType::Boolean => "Boolean",
                PrimitiveType::Byte => "Byte",
                PrimitiveType::Short => "Short",
                PrimitiveType::Int => "Int",
                PrimitiveType::Long => "Long",
                PrimitiveType::Float => "Float",
                PrimitiveType::Double => "Double",
                PrimitiveType::Char => "Char",
            }
        } else {
            match p {
                PrimitiveType::Boolean => "boolean",
                PrimitiveType::Byte => "byte",
                PrimitiveType::Short => "short",
                PrimitiveType::Int => "int",
                PrimitiveType::Long => "long",
                PrimitiveType::Float => "float",
                PrimitiveType::Double => "double",
                PrimitiveType::Char => "char",
            }
        }
        .into()
    }

    /// A class's name in the requesting file's language: a Kotlin file reads
    /// a mapped JVM class by its Kotlin name (`java.util.List` as `List`), a
    /// Java file reads a mapped Kotlin class by its JVM name (`kotlin.String`
    /// as `String`).
    fn display_class_id(&self, type_id: vlie_salsa::TypeId<'db>) -> String {
        let fqn = type_id.fqn(self.db);
        let mut dotted = String::new();
        if !fqn.package.is_empty() {
            dotted.push_str(fqn.package.as_str());
            dotted.push('.');
        }
        for (i, seg) in fqn.class_path.iter().enumerate() {
            if i > 0 {
                dotted.push('.');
            }
            dotted.push_str(seg.as_str());
        }
        let mapped = if self.use_kotlin_style {
            vlie_def::kotlin_mapped_name(&dotted)
        } else {
            Some(vlie_def::jvm_mapped_name(
                &dotted,
                vlie_salsa::TargetPlatform::Jvm,
            ))
            .filter(|name| *name != dotted)
        };
        match mapped {
            Some(name) if self.use_short_names => {
                name.rsplit('.').next().unwrap_or(name).to_owned()
            }
            Some(name) => name.to_owned(),
            None => self.display_type_id(type_id),
        }
    }

    /// A declaration's name exactly as its `FqName` stores it.
    fn display_type_id(&self, type_id: vlie_salsa::TypeId<'db>) -> String {
        let fqn = type_id.fqn(self.db);
        if self.use_short_names {
            fqn.class_path
                .last()
                .map(|s| s.to_string())
                .unwrap_or_else(|| "<empty>".into())
        } else {
            let mut s = if fqn.package.is_empty() {
                String::new()
            } else {
                format!("{}.", fqn.package.as_str())
            };
            for (i, seg) in fqn.class_path.iter().enumerate() {
                if i > 0 {
                    s.push('.');
                }
                s.push_str(seg.as_str());
            }
            s
        }
    }

    /// `<A, B>` after a class name, or nothing when `args` is empty.
    fn write_type_args(&self, out: &mut Parts<'db>, args: &[TypeArg<'db>], depth: usize) {
        if args.is_empty() {
            return;
        }
        out.text("<");
        for (n, arg) in args.iter().enumerate() {
            if n > 0 {
                out.text(", ");
            }
            self.write_type_arg(out, arg, depth + 1);
        }
        out.text(">");
    }

    // `depth` is the nesting level at which this arg is rendered. When called from
    // write_type_args the caller has already incremented; when called from the
    // public display_type_arg entry point depth is 0 (root context).
    fn write_type_arg(&self, out: &mut Parts<'db>, arg: &TypeArg<'db>, depth: usize) {
        match arg {
            TypeArg::Invariant(ty) => self.write_type(out, *ty, depth),
            TypeArg::Covariant(ty) => {
                out.text(if self.use_kotlin_style {
                    "out "
                } else {
                    "? extends "
                });
                self.write_type(out, *ty, depth);
            }
            TypeArg::Contravariant(ty) => {
                out.text(if self.use_kotlin_style {
                    "in "
                } else {
                    "? super "
                });
                self.write_type(out, *ty, depth);
            }
            TypeArg::Star => out.text(if self.use_kotlin_style { "*" } else { "?" }),
        }
    }

    fn write_function(
        &self,
        out: &mut Parts<'db>,
        receiver: Option<&Type<'db>>,
        params: &[Type<'db>],
        ret: Type<'db>,
        suspend: bool,
        depth: usize,
    ) {
        if suspend {
            out.text("suspend ");
        }
        if let Some(recv) = receiver {
            self.write_type(out, *recv, depth + 1);
            out.text(".(");
        } else {
            out.text("(");
        }
        for (n, param) in params.iter().enumerate() {
            if n > 0 {
                out.text(", ");
            }
            self.write_type(out, *param, depth + 1);
        }
        out.text(") -> ");
        self.write_type(out, ret, depth + 1);
    }

    /// A type parameter's name is the one the pool's first copy gives: a
    /// printed type has no compilation, and copies of one class name their
    /// parameters alike.
    fn display_type_param(&self, owner: vlie_salsa::TypeId<'db>, index: u16) -> String {
        vlie_hir::class_type_params(self.db, vlie_def::ClassViewKey::POOL, owner)
            .get(index as usize)
            .map(|p| p.name.as_str().to_string())
            .unwrap_or_else(|| format!("T{}", index))
    }
}

fn nullability_suffix(nullability: Nullability) -> &'static str {
    match nullability {
        Nullability::NotNull => "",
        Nullability::Nullable => "?",
        Nullability::Unknown => "!",
    }
}

// ── tests ─────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::{DeclOrigin, FqName, TestDb, TypeId};
    use vlie_types::{Nullability, PrimitiveType, Type};

    fn new_db() -> TestDb {
        TestDb::default()
    }

    fn int_ty(db: &dyn Db) -> Type<'_> {
        Type::new_primitive(db, PrimitiveType::Int)
    }

    fn printer(db: &dyn Db) -> TypePrinter<'_> {
        TypePrinter::new(db)
    }

    #[test]
    fn error_type() {
        let db = new_db();
        let p = printer(db.db());
        assert_eq!(p.display_type(Type::new_error(db.db())), "<error>");
    }

    #[test]
    fn postponed_type() {
        let db = new_db();
        let p = printer(db.db());
        let postponed = Type::new(
            db.db(),
            TypeKind::InferVar {
                id: vlie_types::InferVarId::new(0),
                flavour: vlie_types::InferVarFlavour::BuilderReceiver,
            },
            Nullability::NotNull,
        );
        assert_eq!(p.display_type(postponed), "<postponed>");
    }

    #[test]
    fn never_type() {
        let db = new_db();
        let p = printer(db.db());
        let never = Type::new_never(db.db(), Nullability::NotNull);
        assert_eq!(p.display_type(never), "Nothing");
    }

    #[test]
    fn never_nullable() {
        let db = new_db();
        let p = printer(db.db());
        let null = Type::null_type(db.db());
        assert_eq!(p.display_type(null), "Nothing?");
    }

    #[test]
    fn unit_type() {
        let db = new_db();
        let p = printer(db.db());
        assert_eq!(p.display_type(Type::new_unit(db.db())), "Unit");
    }

    #[test]
    fn primitive_int() {
        let db = new_db();
        let p = printer(db.db());
        assert_eq!(p.display_type(int_ty(db.db())), "Int");
    }

    #[test]
    fn primitive_boolean() {
        let db = new_db();
        let p = printer(db.db());
        let t = Type::new_primitive(db.db(), PrimitiveType::Boolean);
        assert_eq!(p.display_type(t), "Boolean");
    }

    #[test]
    fn function_type_simple() {
        let db = new_db();
        let p = printer(db.db());
        let param = int_ty(db.db());
        let ret = Type::new_unit(db.db());
        let ft = Type::new(
            db.db(),
            TypeKind::Function {
                receiver: None,
                params: Box::new([param]),
                ret,
                suspend: false,
            },
            Nullability::NotNull,
        );
        assert_eq!(p.display_type(ft), "(Int) -> Unit");
    }

    #[test]
    fn function_type_multi_param() {
        let db = new_db();
        let p = printer(db.db());
        let a = int_ty(db.db());
        let b = Type::new_primitive(db.db(), PrimitiveType::Boolean);
        let ret = Type::new_unit(db.db());
        let ft = Type::new(
            db.db(),
            TypeKind::Function {
                receiver: None,
                params: Box::new([a, b]),
                ret,
                suspend: false,
            },
            Nullability::NotNull,
        );
        assert_eq!(p.display_type(ft), "(Int, Boolean) -> Unit");
    }

    #[test]
    fn function_type_with_receiver() {
        let db = new_db();
        let p = printer(db.db());
        let recv = Type::new_primitive(db.db(), PrimitiveType::Boolean);
        let param = int_ty(db.db());
        let ret = Type::new_unit(db.db());
        let ft = Type::new(
            db.db(),
            TypeKind::Function {
                receiver: Some(recv),
                params: Box::new([param]),
                ret,
                suspend: false,
            },
            Nullability::NotNull,
        );
        assert_eq!(p.display_type(ft), "Boolean.(Int) -> Unit");
    }

    #[test]
    fn function_type_suspend() {
        let db = new_db();
        let p = printer(db.db());
        let param = int_ty(db.db());
        let ret = Type::new_unit(db.db());
        let ft = Type::new(
            db.db(),
            TypeKind::Function {
                receiver: None,
                params: Box::new([param]),
                ret,
                suspend: true,
            },
            Nullability::NotNull,
        );
        assert_eq!(p.display_type(ft), "suspend (Int) -> Unit");
    }

    #[test]
    fn java_void() {
        let db = new_db();
        let p = printer(db.db()).with_kotlin_style(false);
        assert_eq!(p.display_type(Type::new_unit(db.db())), "void");
    }

    #[test]
    fn java_never() {
        let db = new_db();
        let p = printer(db.db()).with_kotlin_style(false);
        let never = Type::new_never(db.db(), Nullability::NotNull);
        assert_eq!(p.display_type(never), "<never>");
    }

    #[test]
    fn intersection_type() {
        let db = new_db();
        let p = printer(db.db());
        let a = int_ty(db.db());
        let b = Type::new_primitive(db.db(), PrimitiveType::Boolean);
        let it = Type::new(
            db.db(),
            TypeKind::Intersection(Box::new([a, b])),
            Nullability::NotNull,
        );
        assert_eq!(p.display_type(it), "Int & Boolean");
    }

    #[test]
    fn flexible_type_displays_lower() {
        let db = new_db();
        let p = printer(db.db());
        let lower = int_ty(db.db());
        let upper = int_ty(db.db());
        let ft = Type::new(
            db.db(),
            TypeKind::Flexible { lower, upper },
            Nullability::Unknown,
        );
        // Nullability::Unknown adds the ! suffix
        assert_eq!(p.display_type(ft), "Int!");
    }

    #[test]
    fn nullability_suffixes() {
        let db = new_db();
        let p = printer(db.db());
        let not_null = Type::new_never(db.db(), Nullability::NotNull);
        let nullable = Type::null_type(db.db());
        let unknown = Type::new_never(db.db(), Nullability::Unknown);
        assert_eq!(p.display_type(not_null), "Nothing");
        assert_eq!(p.display_type(nullable), "Nothing?");
        assert_eq!(p.display_type(unknown), "Nothing!");
    }

    #[test]
    fn type_arg_star() {
        let db = new_db();
        let p = printer(db.db());
        assert_eq!(p.display_type_arg(&TypeArg::Star), "*");
    }

    #[test]
    fn type_arg_invariant() {
        let db = new_db();
        let p = printer(db.db());
        let arg = TypeArg::Invariant(int_ty(db.db()));
        assert_eq!(p.display_type_arg(&arg), "Int");
    }

    #[test]
    fn type_arg_covariant_kotlin() {
        let db = new_db();
        let p = printer(db.db());
        let arg = TypeArg::Covariant(int_ty(db.db()));
        assert_eq!(p.display_type_arg(&arg), "out Int");
    }

    #[test]
    fn type_arg_covariant_java() {
        let db = new_db();
        let p = printer(db.db()).with_kotlin_style(false);
        let arg = TypeArg::Covariant(int_ty(db.db()));
        assert_eq!(p.display_type_arg(&arg), "? extends int");
    }

    #[test]
    fn type_arg_contravariant_kotlin() {
        let db = new_db();
        let p = printer(db.db());
        let arg = TypeArg::Contravariant(int_ty(db.db()));
        assert_eq!(p.display_type_arg(&arg), "in Int");
    }

    #[test]
    fn type_arg_contravariant_java() {
        let db = new_db();
        let p = printer(db.db()).with_kotlin_style(false);
        let arg = TypeArg::Contravariant(int_ty(db.db()));
        assert_eq!(p.display_type_arg(&arg), "? super int");
    }

    #[test]
    fn type_arg_star_java() {
        let db = new_db();
        let p = printer(db.db()).with_kotlin_style(false);
        assert_eq!(p.display_type_arg(&TypeArg::Star), "?");
    }

    #[test]
    fn truncation_fires_at_max_depth() {
        let db = new_db();
        let p = printer(db.db()).with_max_depth(2);
        let inner = int_ty(db.db());
        let arr1 = Type::new(db.db(), TypeKind::Array(inner), Nullability::NotNull);
        let arr2 = Type::new(db.db(), TypeKind::Array(arr1), Nullability::NotNull);
        // depth 0: Array<...> → depth 1: Array<...> → depth 2 >= max → "..."
        assert_eq!(p.display_type(arr2), "Array<Array<...>>");
    }

    #[test]
    fn truncation_fires_java_style() {
        let db = new_db();
        let p = printer(db.db()).with_max_depth(2).with_kotlin_style(false);
        let inner = int_ty(db.db());
        let arr1 = Type::new(db.db(), TypeKind::Array(inner), Nullability::NotNull);
        let arr2 = Type::new(db.db(), TypeKind::Array(arr1), Nullability::NotNull);
        assert_eq!(p.display_type(arr2), "...[][]");
    }

    #[test]
    fn array_kotlin_style() {
        let db = new_db();
        let p = printer(db.db());
        let elem = int_ty(db.db());
        let arr = Type::new(db.db(), TypeKind::Array(elem), Nullability::NotNull);
        assert_eq!(p.display_type(arr), "Array<Int>");
    }

    #[test]
    fn array_java_style() {
        let db = new_db();
        let p = printer(db.db()).with_kotlin_style(false);
        let elem = int_ty(db.db());
        let arr = Type::new(db.db(), TypeKind::Array(elem), Nullability::NotNull);
        assert_eq!(p.display_type(arr), "int[]");
    }

    #[test]
    fn type_param_fallback_format() {
        let db = new_db();
        let p = printer(db.db());
        // DeclOrigin::Error yields a synthetic TypeId whose type_params list is empty,
        // so any index falls through to the "T{n}" fallback.
        let owner = TypeId::new(
            db.db(),
            DeclOrigin::Error,
            FqName::from_segments("test", &["Foo"]),
        );
        let ty = Type::new(
            db.db(),
            TypeKind::TypeParam { owner, index: 3 },
            Nullability::NotNull,
        );
        assert_eq!(p.display_type(ty), "T3");
    }

    #[test]
    fn function_type_no_params() {
        let db = new_db();
        let p = printer(db.db());
        let ret = Type::new_unit(db.db());
        let ft = Type::new(
            db.db(),
            TypeKind::Function {
                receiver: None,
                params: Box::new([]),
                ret,
                suspend: false,
            },
            Nullability::NotNull,
        );
        assert_eq!(p.display_type(ft), "() -> Unit");
    }

    #[test]
    fn function_type_suspend_with_receiver() {
        let db = new_db();
        let p = printer(db.db());
        let recv = int_ty(db.db());
        let ret = Type::new_unit(db.db());
        let ft = Type::new(
            db.db(),
            TypeKind::Function {
                receiver: Some(recv),
                params: Box::new([]),
                ret,
                suspend: true,
            },
            Nullability::NotNull,
        );
        assert_eq!(p.display_type(ft), "suspend Int.() -> Unit");
    }

    #[test]
    fn function_type_nullable() {
        let db = new_db();
        let p = printer(db.db());
        let ret = Type::new_unit(db.db());
        let ft = Type::new(
            db.db(),
            TypeKind::Function {
                receiver: None,
                params: Box::new([int_ty(db.db())]),
                ret,
                suspend: false,
            },
            Nullability::Nullable,
        );
        assert_eq!(p.display_type(ft), "((Int) -> Unit)?");
    }

    #[test]
    fn intersection_nullable() {
        let db = new_db();
        let p = printer(db.db());
        let a = int_ty(db.db());
        let b = Type::new_primitive(db.db(), PrimitiveType::Boolean);
        let it = Type::new(
            db.db(),
            TypeKind::Intersection(Box::new([a, b])),
            Nullability::Nullable,
        );
        assert_eq!(p.display_type(it), "(Int & Boolean)?");
    }

    #[test]
    fn java_primitives_all() {
        let db = new_db();
        let p = printer(db.db()).with_kotlin_style(false);
        let cases = [
            (PrimitiveType::Boolean, "boolean"),
            (PrimitiveType::Byte, "byte"),
            (PrimitiveType::Short, "short"),
            (PrimitiveType::Int, "int"),
            (PrimitiveType::Long, "long"),
            (PrimitiveType::Float, "float"),
            (PrimitiveType::Double, "double"),
            (PrimitiveType::Char, "char"),
        ];
        for (prim, expected) in cases {
            let ty = Type::new_primitive(db.db(), prim);
            assert_eq!(p.display_type(ty), expected, "Java display for {expected}");
        }
    }

    fn class_id<'db>(db: &'db dyn Db, package: &str, path: &[&str]) -> TypeId<'db> {
        TypeId::new(db, DeclOrigin::Error, FqName::from_segments(package, path))
    }

    fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: Vec<TypeArg<'db>>) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: args.into(),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    #[test]
    fn defaults_follow_spec() {
        let db = new_db();
        let p = TypePrinter::new(db.db());
        assert_eq!(p.max_depth, 3);
        assert!(p.use_kotlin_style);
        assert!(p.use_short_names);
    }

    #[test]
    fn default_depth_truncates_past_three_levels() {
        let db = new_db();
        let p = printer(db.db());
        let mut ty = int_ty(db.db());
        for _ in 0..4 {
            ty = Type::new(db.db(), TypeKind::Array(ty), Nullability::NotNull);
        }
        assert_eq!(p.display_type(ty), "Array<Array<Array<...>>>");
    }

    #[test]
    fn flexible_truncates_at_max_depth() {
        let db = new_db();
        let int = int_ty(db.db());
        let flex = Type::new(
            db.db(),
            TypeKind::Flexible {
                lower: int,
                upper: int,
            },
            Nullability::Unknown,
        );
        let arr = Type::new(db.db(), TypeKind::Array(flex), Nullability::NotNull);
        // The flexible type sits at depth 1; its `lower` would be depth 2.
        let p = printer(db.db()).with_max_depth(2);
        assert_eq!(p.display_type(arr), "Array<...!>");
        let p = printer(db.db()).with_max_depth(3);
        assert_eq!(p.display_type(arr), "Array<Int!>");
    }

    #[test]
    fn qualified_names_top_level_and_nested() {
        let db = new_db();
        let list = class_id(db.db(), "app", &["Box"]);
        let item = class_id(db.db(), "app.model", &["Outer", "Item"]);
        let item_ty = applied(db.db(), item, vec![]);
        let ty = applied(db.db(), list, vec![TypeArg::Invariant(item_ty)]);
        let short = printer(db.db());
        assert_eq!(short.display_type(ty), "Box<Item>");
        let qualified = printer(db.db()).with_short_names(false);
        assert_eq!(qualified.display_type(ty), "app.Box<app.model.Outer.Item>");
        assert_eq!(qualified.display_type(item_ty), "app.model.Outer.Item");
        let root = class_id(db.db(), "", &["Top"]);
        assert_eq!(
            qualified.display_type(applied(db.db(), root, vec![])),
            "Top"
        );
    }

    #[test]
    fn alias_displays_name_not_expansion() {
        let db = new_db();
        let alias_id = class_id(db.db(), "app", &["Names"]);
        let string = applied(db.db(), class_id(db.db(), "kotlin", &["String"]), vec![]);
        let list = applied(
            db.db(),
            class_id(db.db(), "kotlin.collections", &["List"]),
            vec![TypeArg::Invariant(string)],
        );
        let alias = Type::new(
            db.db(),
            TypeKind::Alias {
                alias_id,
                expansion: list,
            },
            Nullability::NotNull,
        );
        let p = printer(db.db());
        assert_eq!(p.display_type(alias), "Names");
        assert_eq!(
            printer(db.db()).with_short_names(false).display_type(alias),
            "app.Names"
        );
        let parts = p.display_parts(alias);
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].names, Some(alias_id));
    }

    #[test]
    fn kotlin_file_spells_jvm_mapped_types_in_kotlin() {
        let db = new_db();
        let string = class_id(db.db(), "java.lang", &["String"]);
        let list = class_id(db.db(), "java.util", &["List"]);
        let ty = applied(
            db.db(),
            list,
            vec![TypeArg::Invariant(applied(db.db(), string, vec![]))],
        );
        assert_eq!(printer(db.db()).display_type(ty), "List<String>");
        assert_eq!(
            printer(db.db()).with_short_names(false).display_type(ty),
            "kotlin.collections.List<kotlin.String>"
        );
        let parts = printer(db.db()).display_parts(ty);
        assert_eq!(parts[0].names, Some(list));
    }

    #[test]
    fn java_file_spells_kotlin_mapped_types_in_java() {
        let db = new_db();
        let string = class_id(db.db(), "kotlin", &["String"]);
        let list = class_id(db.db(), "kotlin.collections", &["List"]);
        let ty = applied(
            db.db(),
            list,
            vec![TypeArg::Invariant(applied(db.db(), string, vec![]))],
        );
        let p = printer(db.db()).with_kotlin_style(false);
        assert_eq!(p.display_type(ty), "List<String>");
        let q = p.with_short_names(false);
        assert_eq!(q.display_type(ty), "java.util.List<java.lang.String>");
        let parts = q.display_parts(ty);
        assert_eq!(parts[0].names, Some(list));
    }

    #[test]
    fn unmapped_class_is_spelled_alike_in_both_styles() {
        let db = new_db();
        let ty = applied(db.db(), class_id(db.db(), "app", &["Helper"]), vec![]);
        assert_eq!(printer(db.db()).display_type(ty), "Helper");
        let java = printer(db.db())
            .with_kotlin_style(false)
            .with_short_names(false);
        assert_eq!(java.display_type(ty), "app.Helper");
    }
}
