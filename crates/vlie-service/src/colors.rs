// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Document colors (SPC-0286): the colors Jetpack Compose's
//! `Color(...)` and Android's `Color.rgb` and `Color.argb` calls build from
//! constant arguments, and the edits that change them.
//!
//! A call counts only when inference resolved it to one of those functions,
//! so a `Color` of the user's own gets no swatch. JVM numeric primitives
//! fold constant arithmetic in both languages.

use rowan::TextRange;
use vlie_common::Language;
use vlie_hir::{DefKind, Expr, ExprId, FunctionLoc, LiteralKind, UnaryOp};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_types::constant::Constant;

/// How a call writes its color, which a picked color keeps.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ColorForm {
    /// One `0xAARRGGBB` value.
    Packed,
    /// One argument per channel.
    Channels {
        /// Alpha comes first, as `argb` takes it.
        alpha_first: bool,
        /// The call passes alpha.
        alpha: bool,
        /// The channels are floats from 0 to 1, not integers from 0 to 255.
        float: bool,
    },
}

/// One color a call builds.
#[derive(Clone, Debug, PartialEq)]
pub struct DocumentColor {
    /// The whole call.
    pub call: TextRange,
    /// Its arguments, from the first to the last.
    pub arguments: TextRange,
    /// Red, green, blue and alpha, each from 0 to 1.
    pub rgba: [f64; 4],
    /// How the call writes it.
    pub form: ColorForm,
}

/// The colors the calls of `file` build, in offset order (REQ-9844).
pub fn document_colors(db: &dyn Db, file: SourceFile) -> Vec<DocumentColor> {
    colors(db, file, None)
}

fn colors(db: &dyn Db, file: SourceFile, focus: Option<TextRange>) -> Vec<DocumentColor> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let mut found = Vec::new();
    for func in crate::inline_values::executable_bodies(db, file, &root, focus) {
        let body = vlie_hir::function_body(db, func);
        let span = |e: ExprId<'_>| {
            let ptr = body.source_map.expr_map_back.get(e)?.as_ref()?;
            let start = crate::inline_values::identifier_start(&root, ptr.range)?;
            Some(TextRange::new(start, ptr.range.end()))
        };
        for (expr, data) in body.body.exprs.iter() {
            let Expr::Call {
                method_name,
                args,
                arg_names,
                ..
            } = data
            else {
                continue;
            };
            let Some(call) = span(expr) else { continue };
            if focus.is_some_and(|requested| requested != call) {
                continue;
            }
            let inference = vlie_infer::inference(db, func);
            let resolved = inference.call_resolutions.get(expr);
            let Some(DefKind::Function(member)) = resolved.map(|d| &d.kind) else {
                continue;
            };
            let fqn = member.owner.fqn(db);
            let package = fqn.package.as_str();
            let compose = package == "androidx.compose.ui.graphics" && method_name == "Color";
            let android = package == "android.graphics"
                && fqn.class_path.iter().map(|s| s.as_str()).eq(["Color"])
                && (method_name == "rgb" || method_name == "argb");
            if !compose && !android {
                continue;
            }
            let values: Option<Vec<Value>> = args
                .iter()
                .map(|arg| value_of(db, func, &body.body, *arg, file.language(db)))
                .collect();
            let Some(mut values) =
                values.and_then(|v| channels(v, arg_names, method_name == "argb"))
            else {
                continue;
            };
            if file.language(db) == Language::Java
                && android
                && matches!(
                    crate::hover::parameters(db, crate::navigation::view_of(db, file), *member)
                        .first(),
                    Some((
                        _,
                        vlie_def::TypeRef::Primitive(vlie_def::PrimitiveType::Float)
                    ))
                )
            {
                for channel in &mut values {
                    if let Value::Integer(i) = *channel {
                        *channel = Value::Float(f64::from(i as f32));
                    }
                }
            }
            let Some((rgba, form)) = color_of(&values, method_name == "argb") else {
                continue;
            };
            let (Some(mut first), Some(last)) = (
                args.first().and_then(|a| span(*a)),
                args.last().and_then(|a| span(*a)),
            ) else {
                continue;
            };
            // Rewrite named calls in positional order. Include the first
            // label in the edit so it cannot bind a new channel by mistake.
            if arg_names.first().is_some_and(Option::is_some) {
                let Some(argument) =
                    root.token_at_offset(first.start())
                        .right_biased()
                        .and_then(|t| {
                            t.parent_ancestors()
                                .find(|n| n.kind() == vlie_common::SyntaxKind::KT_VALUE_ARG)
                        })
                else {
                    continue;
                };
                first = crate::structure::declaration_range(&argument);
            }
            found.push(DocumentColor {
                call,
                arguments: first.cover(last),
                rgba,
                form,
            });
        }
    }
    found.sort_by_key(|color| color.call.start());
    found
}

/// The edit that writes `rgba` into the call at `call`, in the call's own
/// form, and the call as it then reads (REQ-9845).
pub fn color_presentation(
    db: &dyn Db,
    file: SourceFile,
    call: TextRange,
    rgba: [f64; 4],
) -> Option<(TextRange, String, String)> {
    let color = colors(db, file, Some(call)).into_iter().next()?;
    let java = file.language(db) == Language::Java;
    let arguments = write(rgba, color.form, java);
    let text = file.content(db);
    let before = text.get(usize::from(call.start())..usize::from(color.arguments.start()))?;
    let after = text.get(usize::from(color.arguments.end())..usize::from(call.end()))?;
    Some((
        color.arguments,
        arguments.clone(),
        format!("{before}{arguments}{after}"),
    ))
}

/// A constant argument's value.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Value {
    Integer(i64),
    Float(f64),
}

fn value_of<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &vlie_hir::Body<'db>,
    expr: ExprId<'db>,
    language: Language,
) -> Option<Value> {
    let value = if language == Language::Java {
        vlie_resolve::constant::constant_value(db, func, expr)?
    } else {
        kotlin_constant(db, func, body, expr, &mut 128)?
    };
    match value {
        Constant::Byte(v) => Some(Value::Integer(v.into())),
        Constant::Short(v) => Some(Value::Integer(v.into())),
        Constant::Char(v) => Some(Value::Integer(v.into())),
        Constant::Int(v) => Some(Value::Integer(v.into())),
        Constant::Long(v) => Some(Value::Integer(v)),
        Constant::Float(v) => Some(Value::Float(v.into())),
        Constant::Double(v) => Some(Value::Float(v)),
        Constant::Boolean(_) | Constant::String(_) => None,
    }
}

/// Fold Kotlin numeric expressions with the JVM operator primitives. Limit
/// total work per argument even for cyclic or exponentially branching constants.
fn kotlin_constant<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &vlie_hir::Body<'db>,
    expr: ExprId<'db>,
    fuel: &mut usize,
) -> Option<Constant> {
    use vlie_hir::BinaryOp;
    use vlie_types::constant::{BinaryOperator, UnaryOperator, fold_binary, fold_unary};

    *fuel = fuel.checked_sub(1)?;
    let mut eval = |id| kotlin_constant(db, func, body, id, fuel);
    match &body.exprs[expr] {
        Expr::Literal(literal) => match literal.kind {
            LiteralKind::Int(v) => Some(i32::try_from(v).map_or(Constant::Long(v), Constant::Int)),
            LiteralKind::Long(v) => Some(Constant::Long(v)),
            LiteralKind::Float(v) => Some(Constant::Float(v)),
            LiteralKind::Double(v) => Some(Constant::Double(v)),
            _ => None,
        },
        Expr::UnaryOp { expr, op } => fold_unary(
            match op {
                UnaryOp::Neg => UnaryOperator::Neg,
                UnaryOp::Plus => UnaryOperator::Plus,
                _ => return None,
            },
            &eval(*expr)?,
        ),
        Expr::BinaryOp { lhs, rhs, op } => fold_binary(
            match op {
                BinaryOp::Add => BinaryOperator::Add,
                BinaryOp::Sub => BinaryOperator::Sub,
                BinaryOp::Mul => BinaryOperator::Mul,
                BinaryOp::Div => BinaryOperator::Div,
                BinaryOp::Mod => BinaryOperator::Rem,
                _ => return None,
            },
            &eval(*lhs)?,
            &eval(*rhs)?,
        ),
        Expr::Call {
            receiver: Some(receiver),
            method_name,
            args,
            ..
        } if method_name == "toInt" && args.is_empty() => {
            eval(*receiver)?.cast(vlie_types::PrimitiveType::Int)
        }
        Expr::Path(_) | Expr::FieldAccess { .. } => {
            let init = constant_property(db, func, body, expr)?;
            let lowered = vlie_hir::function_body(db, init);
            kotlin_constant(db, init, &lowered.body, lowered.body.body_expr?, fuel)
        }
        _ => None,
    }
}

fn constant_property<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &vlie_hir::Body<'db>,
    expr: ExprId<'db>,
) -> Option<FunctionLoc<'db>> {
    use vlie_def::{Item, ItemLoc, MemberItem, Modifiers};

    let inference = vlie_infer::inference(db, func);
    let resolution = inference
        .path_resolutions
        .get(expr)
        .or_else(|| inference.field_resolutions.get(expr));
    let (file, id) = match resolution.map(|d| d.kind) {
        Some(kind @ (DefKind::Property(_) | DefKind::Field(_))) => {
            let location = crate::navigation::def_location(db, &kind)?;
            (location.file, Some(location.ast_id))
        }
        None => (func.file(db), None),
        _ => return None,
    };
    let tree = vlie_def::queries::item_tree(db, db.lookup_file(file)?);
    let name = match &body.exprs[expr] {
        Expr::Path(path) if path.segments.len() == 1 => Some(path.segments[0].as_str()),
        _ => None,
    };
    let mut classes = Vec::new();
    for (index, item) in tree.items.iter().enumerate() {
        let loc = ItemLoc::top_level(index as u32);
        match item {
            Item::Property(p)
                if p.modifiers.contains(Modifiers::CONST)
                    && id.map_or_else(|| name == Some(p.name.as_str()), |id| p.ast_id == id) =>
            {
                return Some(FunctionLoc::of_member(db, file, loc, 0));
            }
            Item::Class(c) if id.is_some() => classes.push((loc, c.as_ref())),
            _ => {}
        }
    }
    while let Some((loc, class)) = classes.pop() {
        for (index, m) in class.members.iter().enumerate() {
            match m {
                MemberItem::Property(p)
                    if Some(p.ast_id) == id && p.modifiers.contains(Modifiers::CONST) =>
                {
                    return Some(FunctionLoc::of_member(db, file, loc, index as u32));
                }
                MemberItem::Nested(c) => classes.push((loc.clone().nested(index as u32), c)),
                _ => {}
            }
        }
    }
    None
}

/// Put named channels in parameter order before interpreting their values.
fn channels(
    values: Vec<Value>,
    names: &[Option<smol_str::SmolStr>],
    alpha_first: bool,
) -> Option<Vec<Value>> {
    if names.iter().all(Option::is_none) || values.len() == 1 {
        return Some(values);
    }
    let order = if alpha_first {
        ["alpha", "red", "green", "blue"]
    } else {
        ["red", "green", "blue", "alpha"]
    };
    let mut slots = vec![None; values.len()];
    for (position, value) in values.into_iter().enumerate() {
        let index = match names.get(position)?.as_deref() {
            Some(name) => order
                .iter()
                .position(|&n| n == name || n.get(..1) == Some(name))?,
            None => position,
        };
        if slots.get_mut(index)?.replace(value).is_some() {
            return None;
        }
    }
    slots.into_iter().collect()
}

/// The color `values` build, and its form: one packed value, or three or
/// four channels, all integers from 0 to 255 or all floats from 0 to 1.
fn color_of(values: &[Value], alpha_first: bool) -> Option<([f64; 4], ColorForm)> {
    if let [Value::Integer(packed)] = values {
        let channel = |shift: u32| ((*packed >> shift) & 0xFF) as f64 / 255.0;
        return Some((
            [channel(16), channel(8), channel(0), channel(24)],
            ColorForm::Packed,
        ));
    }
    let float = values.iter().all(|v| matches!(v, Value::Float(_)));
    let channels: Option<Vec<f64>> = values
        .iter()
        .map(|v| match *v {
            Value::Integer(i) if !float && (0..=255).contains(&i) => Some(i as f64 / 255.0),
            Value::Float(f) if float && (0.0..=1.0).contains(&f) => Some(f),
            _ => None,
        })
        .collect();
    let channels = channels?;
    let (rgb, alpha) = match (channels.as_slice(), alpha_first) {
        ([r, g, b], false) => ([*r, *g, *b], None),
        ([r, g, b, a], false) => ([*r, *g, *b], Some(*a)),
        ([a, r, g, b], true) => ([*r, *g, *b], Some(*a)),
        _ => return None,
    };
    Some((
        [rgb[0], rgb[1], rgb[2], alpha.unwrap_or(1.0)],
        ColorForm::Channels {
            alpha_first,
            alpha: alpha.is_some(),
            float,
        },
    ))
}

/// The arguments that write `rgba` in `form`.
fn write(rgba: [f64; 4], form: ColorForm, java: bool) -> String {
    let byte = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u32;
    match form {
        ColorForm::Packed => {
            let packed =
                byte(rgba[3]) << 24 | byte(rgba[0]) << 16 | byte(rgba[1]) << 8 | byte(rgba[2]);
            // A Java long literal needs its suffix; Kotlin reads a hex
            // literal past `Int.MAX_VALUE` as a `Long` on its own.
            let suffix = if java { "L" } else { "" };
            format!("0x{packed:08X}{suffix}")
        }
        ColorForm::Channels {
            alpha_first,
            alpha,
            float,
        } => {
            let channel = |c: f64| {
                if float {
                    format!("{}f", (c.clamp(0.0, 1.0) * 1000.0).round() / 1000.0)
                } else {
                    byte(c).to_string()
                }
            };
            let rgb = [channel(rgba[0]), channel(rgba[1]), channel(rgba[2])];
            let mut parts: Vec<String> = Vec::new();
            if alpha && alpha_first {
                parts.push(channel(rgba[3]));
            }
            parts.extend(rgb);
            if alpha && !alpha_first {
                parts.push(channel(rgba[3]));
            }
            parts.join(", ")
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    // As Compose declares it: the class's own constructor takes a form no
    // call here passes, so a `Color(...)` call is one of the functions.
    const COMPOSE: &str = "package androidx.compose.ui.graphics\nclass Color internal constructor(val bits: Boolean)\nfun Color(color: Long): Color = Color(true)\nfun Color(red: Int, green: Int, blue: Int, alpha: Int = 255): Color = Color(true)\n";
    const ANDROID: &str = "package android.graphics;\npublic class Color {\n  public static int rgb(int r, int g, int b) { return 0; }\n  public static int argb(int a, int r, int g, int b) { return 0; }\n}\n";

    /// REQ-9844: a Compose hex call and a channel call give their colors,
    /// and a call with a non-constant argument gives none, in Kotlin.
    #[test]
    fn compose_calls_with_constant_arguments_give_their_colors() {
        // One file, because Kotlin resolves a source top-level function in
        // its own file only (BUG-0827); Compose itself comes from a library.
        let text = format!(
            "{COMPOSE}fun f(n: Int) {{\n    val a = Color(0xFF336699)\n    val b = Color(255, 0, 0)\n    val c = Color(n, 0, 0)\n}}\n"
        );
        let text = text.as_str();
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = document_colors(db.db(), file);
        let calls: Vec<&str> = found
            .iter()
            .map(|c| &text[std::ops::Range::<usize>::from(c.call)])
            .collect();
        assert_eq!(calls, ["Color(0xFF336699)", "Color(255, 0, 0)"]);
        assert_eq!(found[0].form, ColorForm::Packed);
        let blue = found[0].rgba[2];
        assert!((blue - 0x99 as f64 / 255.0).abs() < 1e-9, "{found:?}");
        assert_eq!(found[1].rgba, [1.0, 0.0, 0.0, 1.0]);
    }

    /// REQ-9844, REQ-9845: Android's `argb` gives its color in Java, and a
    /// picked color is written back in the call's own form.
    #[test]
    fn android_argb_gives_its_color_and_keeps_its_form() {
        let text = "import android.graphics.Color;\nclass A {\n  static final int ALPHA = 128;\n  int c = 0;\n  int f() { return Color.argb(ALPHA, 255, 0, 0); }\n}\n";
        let mut db = TestDb::new();
        db.add_java(ANDROID);
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = document_colors(db.db(), file);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!((found[0].rgba[3] - 128.0 / 255.0).abs() < 1e-9);
        let (_, arguments, label) =
            color_presentation(db.db(), file, found[0].call, [0.0, 0.0, 1.0, 1.0]).unwrap();
        assert_eq!(arguments, "255, 0, 0, 255");
        assert_eq!(label, "Color.argb(255, 0, 0, 255)");
    }

    #[test]
    fn compose_palette_initializers_fold_constants_and_named_channels() {
        let text = format!(
            "{COMPOSE}fun Color(color: Int): Color = Color(true)\nconst val HALF = 120 + 7\nval packed = Color(0xFF112233.toInt())\nobject Palette {{ val named = Color(blue = 0, red = HALF * 2, green = 255) }}\n"
        );
        let mut db = TestDb::new();
        let file = db.add_kotlin(&text).0;
        db.seal_workspace();
        let colors = document_colors(db.db(), file);
        assert_eq!(colors.len(), 2, "{colors:?}");
        assert_eq!(
            colors[0].rgba,
            [17.0 / 255.0, 34.0 / 255.0, 51.0 / 255.0, 1.0]
        );
        assert_eq!(colors[1].rgba, [254.0 / 255.0, 1.0, 0.0, 1.0]);
        let (_, _, label) =
            color_presentation(db.db(), file, colors[1].call, [1.0, 0.0, 0.0, 1.0]).unwrap();
        assert_eq!(label, "Color(255, 0, 0)");
    }

    #[test]
    fn java_widens_integer_arguments_to_float_channels() {
        let mut db = TestDb::new();
        db.add_java("package android.graphics; public class Color { public static int rgb(float r, float g, float b) { return 0; } }");
        let file = db
            .add_java("import android.graphics.Color; class A { int c = Color.rgb(1, 0.5f, 0); }")
            .0;
        db.seal_workspace();
        assert_eq!(document_colors(db.db(), file)[0].rgba, [1.0, 0.5, 0.0, 1.0]);
    }

    /// REQ-9845: a packed Kotlin call is written back as a hex value.
    #[test]
    fn a_packed_call_is_written_back_as_hex() {
        let text = format!("{COMPOSE}fun f() {{ val a = Color(0xFF336699) }}\n");
        let mut db = TestDb::new();
        let file = db.add_kotlin(&text).0;
        db.seal_workspace();
        let color = &document_colors(db.db(), file)[0];
        let (_, arguments, _) =
            color_presentation(db.db(), file, color.call, [1.0, 0.0, 0.0, 1.0]).unwrap();
        assert_eq!(arguments, "0xFFFF0000");
    }
}
