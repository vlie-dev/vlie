// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::fmt::Write;

use rustc_hash::FxHashMap;
use vlie_salsa::Db;
use vlie_type_model::{CaptureSite, Nullability, PrimitiveType, Type, TypeArg, TypeKind};

/// One part of a printed type: its text, and the class the text names, so an
/// editor can link `Helper` in `Map<String, Helper>` to its declaration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypePart<'db> {
    /// The text.
    pub text: String,
    /// The class it names, or `None` for punctuation, keywords, primitives
    /// and type parameters.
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

    fn capture_ref(&mut self, id: usize) {
        self.text("capture#");
        if let Some(last) = self.parts.last_mut() {
            let _ = write!(last.text, "{id}");
        }
    }

    fn capture_prefix(&mut self, id: usize, suffix: &str) {
        self.capture_ref(id);
        self.text(suffix);
    }

    fn joined(self) -> String {
        self.parts.into_iter().map(|part| part.text).collect()
    }
}

/// Identity of a captured type variable: the class that owns the parameter,
/// the parameter's declaration index, and the capture conversion site.
type CaptureKey<'db> = (vlie_salsa::TypeId<'db>, u16, CaptureSite);

/// Capture numbering state shared across all `display_*` calls on one
/// [`TypePrinter`], so distinct captures within a single rendering or
/// diagnostic message receive distinct 1-based numbers (`capture#1`,
/// `capture#2`, ...) and self-referential capture placeholders resolve to
/// their enclosing capture.
#[derive(Default)]
struct CaptureState<'db> {
    /// Capture identities mapped to their 1-based display number (`1`, `2`,
    /// ...). Keying on `(owner, index, site)` rather than the full interned
    /// `Type` keeps one number when mutually bounded captures appear in both
    /// their pass-1 and finalized forms.
    assigned: FxHashMap<CaptureKey<'db>, usize>,
    /// Stack of captures currently being rendered, outermost to innermost:
    /// `(capture_key, capture_number)`.
    active: Vec<(CaptureKey<'db>, usize)>,
}

/// Pops the active capture entry when dropped so Salsa cancellation unwinds
/// leave [`CaptureState::active`] balanced.
struct ActiveCaptureGuard<'a, 'db>(&'a RefCell<CaptureState<'db>>);

impl Drop for ActiveCaptureGuard<'_, '_> {
    fn drop(&mut self) {
        self.0.borrow_mut().active.pop();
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
    captures: RefCell<CaptureState<'db>>,
}

impl<'db> TypePrinter<'db> {
    /// Creates a printer with Kotlin style, short names, and `max_depth = 3`.
    pub fn new(db: &'db dyn Db) -> Self {
        TypePrinter {
            db,
            max_depth: 3,
            use_kotlin_style: true,
            use_short_names: true,
            captures: RefCell::new(CaptureState::default()),
        }
    }

    /// Sets the maximum nesting depth before emitting `...`.
    pub fn with_max_depth(mut self, depth: usize) -> Self {
        self.max_depth = depth;
        self
    }

    /// Chooses Kotlin-style (`true`) or Java-style (`false`) syntax.
    pub fn with_kotlin_style(mut self, yes: bool) -> Self {
        self.use_kotlin_style = yes;
        self
    }

    /// Chooses short simple names (`true`) or fully-qualified names (`false`).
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

    /// Render a type as its parts, each naming the class it shows, which
    /// together read as [`Self::display_type`] does.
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
        // `I? & J?` is nullable because each part is.
        let parts_say_so = nullability == Nullability::Nullable
            && matches!(kind, TypeKind::Intersection(parts) if !parts.is_empty()
                && parts
                    .iter()
                    .all(|part| part.nullability(self.db) == Nullability::Nullable));
        let suffix = if self.use_kotlin_style && !parts_say_so {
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
        self.write_kind(out, ty, kind, depth);
        if parenthesized {
            out.text(")");
        }
        out.text(suffix);
    }

    fn write_kind(&self, out: &mut Parts<'db>, ty: Type<'db>, kind: &TypeKind<'db>, depth: usize) {
        match kind {
            TypeKind::Error => out.text("<error>"),
            // An untyped integer constant reads as its default type.
            TypeKind::IntegerLiteral(c) => out.text(if c.unsigned { "UInt" } else { "Int" }),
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
            TypeKind::Primitive(p) => self.write_primitive(out, *p),
            TypeKind::Applied {
                base,
                args,
                outer: Some(outer),
            } => {
                // An inner class with its enclosing type, as javac writes it:
                // `Outer<String>.Inner<Integer>`.
                let simple = base
                    .fqn_ref(self.db)
                    .class_path
                    .last()
                    .map(|s| s.as_str().to_owned())
                    .unwrap_or_else(|| "<empty>".into());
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
                if let (true, TypeKind::Primitive(p)) = (self.use_kotlin_style, elem.kind(self.db))
                {
                    // Kotlin reads `int[]` as `IntArray`.
                    let class = p.kotlin_array_class_name();
                    out.text(if self.use_short_names {
                        class.strip_prefix("kotlin.").unwrap_or(class)
                    } else {
                        class
                    });
                } else if self.use_kotlin_style {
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
                if let Some(raw_index) = Type::decode_capture_placeholder(*index) {
                    if let Some(id) = self.active_capture_for_placeholder(*owner, raw_index) {
                        out.capture_ref(id);
                    } else {
                        out.text(&self.display_type_param(*owner, raw_index));
                    }
                } else {
                    out.text(&self.display_type_param(*owner, *index));
                }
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
                    self.write_kind(out, *lower, lower.kind(self.db), depth + 1);
                }
            }
            TypeKind::InferVar { .. } => out.text("<postponed>"),
            TypeKind::Captured {
                owner,
                index,
                upper,
                lower,
                site,
                ..
            } => {
                let key = (*owner, *index, *site);
                let id = self.capture_number(key);
                if self.active_capture_by_id(id) {
                    out.capture_ref(id);
                    return;
                }
                self.captures.borrow_mut().active.push((key, id));
                let _guard = ActiveCaptureGuard(&self.captures);
                match lower {
                    Some(lower) => {
                        out.capture_prefix(id, " of ? super ");
                        self.write_type(out, *lower, depth + 1);
                    }
                    None if upper.is_bare(self.db, vlie_salsa::WellKnownType::JavaLangObject) => {
                        out.capture_prefix(id, " of ?");
                    }
                    None => {
                        out.capture_prefix(id, " of ? extends ");
                        let upper = ty.captured_upper(self.db).unwrap_or(*upper);
                        self.write_type(out, upper, depth + 1);
                    }
                }
            }
        }
    }

    fn capture_number(&self, key: CaptureKey<'db>) -> usize {
        let mut state = self.captures.borrow_mut();
        if let Some(&id) = state.assigned.get(&key) {
            id
        } else {
            let id = state.assigned.len() + 1;
            state.assigned.insert(key, id);
            id
        }
    }

    fn active_capture_by_id(&self, id: usize) -> bool {
        self.captures
            .borrow()
            .active
            .iter()
            .any(|&(_, active_id)| active_id == id)
    }

    fn active_capture_for_placeholder(
        &self,
        owner: vlie_salsa::TypeId<'db>,
        raw_index: u16,
    ) -> Option<usize> {
        self.captures
            .borrow()
            .active
            .iter()
            .rev()
            .find(|&&((o, idx, _), _)| o == owner && idx == raw_index)
            .map(|&(_, id)| id)
    }

    fn write_primitive(&self, out: &mut Parts<'db>, p: PrimitiveType) {
        if self.use_kotlin_style {
            out.text(self.kotlin_prefix());
            out.text(kotlin_primitive(p));
        } else {
            out.text(java_primitive(p));
        }
    }

    /// The package qualifier of a Kotlin built-in when names are not short.
    fn kotlin_prefix(&self) -> &'static str {
        if self.use_short_names { "" } else { "kotlin." }
    }

    /// A class's name in the requesting file's language: a Kotlin file reads
    /// a mapped JVM class by its Kotlin name (`java.util.List` as `List`), a
    /// Java file reads a mapped Kotlin class by its JVM name (`kotlin.String`
    /// as `String`).
    fn display_class_id(&self, type_id: vlie_salsa::TypeId<'db>) -> String {
        let package = type_id.fqn_ref(self.db).package.as_str();
        let may_map = if self.use_kotlin_style {
            package.starts_with("java.")
        } else {
            package.starts_with("kotlin")
        };
        if !may_map {
            return self.display_type_id(type_id);
        }
        let dotted = self.dotted_name(type_id);
        let mapped = if self.use_kotlin_style {
            vlie_metadata_kotlin::kotlin_mapped_name(&dotted)
        } else {
            Some(vlie_declaration_types::jvm_mapped_name(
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
            None if self.use_short_names => self.display_type_id(type_id),
            None => dotted,
        }
    }

    /// A declaration's name exactly as its `FqName` stores it, short or
    /// qualified.
    fn display_type_id(&self, type_id: vlie_salsa::TypeId<'db>) -> String {
        if self.use_short_names {
            type_id
                .fqn_ref(self.db)
                .class_path
                .last()
                .map(|s| s.as_str().to_owned())
                .unwrap_or_else(|| "<empty>".into())
        } else {
            self.dotted_name(type_id)
        }
    }

    /// `package.Outer.Inner`, without the leading dot when the package is
    /// empty.
    fn dotted_name(&self, type_id: vlie_salsa::TypeId<'db>) -> String {
        let fqn = type_id.fqn_ref(self.db);
        let mut s = String::new();
        if !fqn.package.is_empty() {
            s.push_str(fqn.package.as_str());
            s.push('.');
        }
        for (i, seg) in fqn.class_path.iter().enumerate() {
            if i > 0 {
                s.push('.');
            }
            s.push_str(seg.as_str());
        }
        s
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
        vlie_hir_queries::class_type_params(
            self.db,
            vlie_declaration_index::ClassViewKey::POOL,
            owner,
        )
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

/// The Kotlin built-in name of a JVM primitive (`int` as `Int`).
fn kotlin_primitive(p: PrimitiveType) -> &'static str {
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
}

/// The Java keyword name of a JVM primitive (`int`).
fn java_primitive(p: PrimitiveType) -> &'static str {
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
