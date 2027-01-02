// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Document colors (SPC-0286): the colors Jetpack Compose's
//! `Color(...)` and Android's `Color.rgb` and `Color.argb` calls build from
//! constant arguments, and the edits that change them.
//!
//! A call counts only when inference resolved it to one of those functions,
//! so a `Color` of the user's own gets no swatch. JVM numeric primitives
//! fold constant arithmetic in both languages.

use rowan::{TextRange, TextSize};
use vlie_core::Language;
use vlie_hir_queries::{DefKind, Expr, ExprId, FunctionLoc};
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, SourceFile, VlieDatabase};
use vlie_type_model::constant::Constant;

/// How a call writes its color, which a picked color keeps. The channels are
/// red, green and blue, with alpha before or after them.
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
    /// Its arguments as written, each with the place of its value among the
    /// ones [`ColorForm`] orders.
    pub arguments: Vec<(TextRange, usize)>,
    /// Red, green, blue and alpha, each from 0 to 1.
    pub rgba: [f64; 4],
    /// How the call writes it.
    pub form: ColorForm,
}

/// The colors the calls of `file` build, in offset order (REQ-9844).
pub fn document_colors(db: &VlieDatabase, file: SourceFile) -> Vec<DocumentColor> {
    colors(db, file, None)
}

fn colors(db: &VlieDatabase, file: SourceFile, focus: Option<TextRange>) -> Vec<DocumentColor> {
    if !crate::semantic(db) {
        return Vec::new();
    }
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let mut found = Vec::new();
    for func in crate::inline_values::executable_bodies(db, file, &root, focus) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let span = |e: ExprId<'_>| {
            let ptr = body.source_map.expr_source(e)?.as_ref()?;
            let start = crate::inline_values::identifier_start(&root, ptr.file_range(body_base))?;
            Some(TextRange::new(start, ptr.file_range(body_base).end()))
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
            // Only these names build a color, so no other call is resolved.
            if !matches!(method_name.as_str(), "Color" | "rgb" | "argb") {
                continue;
            }
            let Some(call) = span(expr) else { continue };
            if focus.is_some_and(|requested| requested != call) {
                continue;
            }
            let inference = vlie_inference_bodies::inference(db, func);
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
            let Some(slots) = slots(arg_names, args.len(), method_name == "argb") else {
                continue;
            };
            let read: Option<Vec<(usize, Value, TextRange)>> = args
                .iter()
                .zip(slots)
                .map(|(&arg, slot)| {
                    Some((
                        slot,
                        value_of(db, func, arg, file.language(db))?,
                        span(arg)?,
                    ))
                })
                .collect();
            let Some(mut read) = read else { continue };
            let arguments = read.iter().map(|&(slot, _, range)| (range, slot)).collect();
            read.sort_by_key(|&(slot, ..)| slot);
            let mut values: Vec<Value> = read.into_iter().map(|(_, value, _)| value).collect();
            if file.language(db) == Language::Java
                && android
                && matches!(
                    crate::render::parameters(db, crate::navigation::view_of(db, file), *member)
                        .first(),
                    Some((
                        _,
                        vlie_item_tree::TypeRef::Primitive(vlie_item_tree::PrimitiveType::Float)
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
            found.push(DocumentColor {
                call,
                arguments,
                rgba,
                form,
            });
        }
    }
    found.sort_by_key(|color| color.call.start());
    found
}

/// The edit that writes `rgba` into the call at `call`, in the call's own
/// form, and the call as it then reads (REQ-9845). Non-finite channel
/// values cannot be written as a color literal.
pub fn color_presentation(
    db: &VlieDatabase,
    file: SourceFile,
    call: TextRange,
    rgba: [f64; 4],
) -> Option<(TextRange, String, String)> {
    if !rgba.iter().all(|channel| channel.is_finite()) {
        return None;
    }
    let color = colors(db, file, Some(call)).into_iter().next()?;
    let java = file.language(db) == Language::Java;
    let values = write(rgba, color.form, java);
    let text = file.content(db);
    let between = |from: TextSize, to: TextSize| text.get(usize::from(from)..usize::from(to));
    let edit = color.arguments.first()?.0.cover(color.arguments.last()?.0);
    // The names, comments and layout between the values stay as written.
    let mut arguments = String::new();
    let mut at = edit.start();
    for (argument, slot) in &color.arguments {
        arguments.push_str(between(at, argument.start())?);
        arguments.push_str(values.get(*slot)?);
        at = argument.end();
    }
    let before = between(call.start(), edit.start())?;
    let after = between(edit.end(), call.end())?;
    let label = format!("{before}{arguments}{after}");
    Some((edit, arguments, label))
}

/// A constant argument's value.
#[derive(Copy, Clone, Debug, PartialEq)]
enum Value {
    Integer(i128),
    Float(f64),
}

fn value_of<'db>(
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    expr: ExprId<'db>,
    language: Language,
) -> Option<Value> {
    let value = if language == Language::Java {
        vlie_name_resolution::constant::constant_value(db, func, expr)?
    } else {
        vlie_name_resolution::constant::kotlin_constant_value(db, func, expr)?
    };
    match value {
        Constant::Byte(v) => Some(Value::Integer(v.into())),
        Constant::Short(v) => Some(Value::Integer(v.into())),
        Constant::Char(v) => Some(Value::Integer(v.into())),
        Constant::Int(v) => Some(Value::Integer(v.into())),
        Constant::Long(v) => Some(Value::Integer(v.into())),
        Constant::Unsigned(v) => Some(Value::Integer(v.magnitude().into())),
        Constant::Float(v) => Some(Value::Float(v.into())),
        Constant::Double(v) => Some(Value::Float(v)),
        Constant::Boolean(_) | Constant::String(_) => None,
    }
}

/// The channel each of `count` arguments sets, in the order the call takes
/// them, or `None` when one names no channel or a channel twice.
fn slots(
    names: &[Option<smol_str::SmolStr>],
    count: usize,
    alpha_first: bool,
) -> Option<Vec<usize>> {
    if names.iter().all(Option::is_none) || count == 1 {
        return Some((0..count).collect());
    }
    let order = if alpha_first {
        ["alpha", "red", "green", "blue"]
    } else {
        ["red", "green", "blue", "alpha"]
    };
    let mut slots = Vec::with_capacity(count);
    for position in 0..count {
        let slot = match names.get(position)?.as_deref() {
            Some(name) => order
                .iter()
                .position(|&n| n == name || n.get(..1) == Some(name))?,
            None => position,
        };
        if slot >= count || slots.contains(&slot) {
            return None;
        }
        slots.push(slot);
    }
    Some(slots)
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

/// The values that write `rgba` in `form`, in the order the call takes them.
fn write(rgba: [f64; 4], form: ColorForm, java: bool) -> Vec<String> {
    let byte = |c: f64| (c.clamp(0.0, 1.0) * 255.0).round() as u32;
    match form {
        ColorForm::Packed => {
            let packed =
                byte(rgba[3]) << 24 | byte(rgba[0]) << 16 | byte(rgba[1]) << 8 | byte(rgba[2]);
            // A Java long literal needs its suffix; Kotlin reads a hex
            // literal past `Int.MAX_VALUE` as a `Long` on its own.
            let suffix = if java { "L" } else { "" };
            vec![format!("0x{packed:08X}{suffix}")]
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
            parts
        }
    }
}
