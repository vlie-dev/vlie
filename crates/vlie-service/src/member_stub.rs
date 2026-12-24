// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The source text that declares an override of an inherited member: its
//! signature as a member of the overriding class, and a body stub. Every
//! generated member declaration is written by this renderer.
//!
//! Type parameters of the declaring class take the arguments the overriding
//! class gives them, and a type the class's file doesn't name by its simple
//! name is written qualified, so the stub needs no import.

mod declared;
mod types;

use std::fmt::Write as _;

use smol_str::SmolStr;
use vlie_def::{Modifiers, Visibility};
use vlie_hir::MemberId;
use vlie_salsa::TypeId;

use crate::access::Access;

pub(crate) use self::declared::Declared;
use self::types::Types;

/// A generated member declaration, unindented, laid out by depth so that any
/// indentation unit can render it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemberStub {
    lines: Vec<(u8, String)>,
    /// The line a snippet selects: the body's statement.
    selected: usize,
}

impl MemberStub {
    /// The declaration's text, one `unit` per level of depth, and no
    /// indentation on its first line.
    pub(crate) fn text(&self, unit: &str) -> String {
        self.lines
            .iter()
            .map(|(depth, line)| format!("{}{line}", unit.repeat(usize::from(*depth))))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The declaration after the `comments` written among the modifiers it
    /// replaces, which stay in the file.
    pub(crate) fn preceded_by(mut self, comments: &[SmolStr]) -> Self {
        self.selected += comments.len();
        self.lines.splice(
            0..0,
            comments.iter().map(|comment| (0, comment.to_string())),
        );
        self
    }

    /// The line a snippet selects.
    pub(crate) fn selected_line(&self) -> &str {
        self.lines
            .get(self.selected)
            .map_or("", |(_, line)| line.as_str())
    }

    /// The same text as an LSP snippet that selects the body's statement.
    pub(crate) fn snippet(&self, unit: &str) -> String {
        self.lines
            .iter()
            .enumerate()
            .map(|(i, (depth, line))| {
                let indent = unit.repeat(usize::from(*depth));
                if i == self.selected {
                    format!("{indent}${{0:{}}}", snippet_escape(line))
                } else {
                    format!("{indent}{}", snippet_escape(line))
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

/// `text` as literal text of an LSP snippet.
pub(crate) fn snippet_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('$', "\\$")
        .replace('}', "\\}")
}

/// What the class overriding a member already wrote or requires of the
/// declaration.
#[derive(Clone, Debug, Default)]
pub(crate) struct Written {
    /// Modifiers written before the cursor that the stub replaces and so
    /// repeats, visibility and `override` aside.
    pub(crate) modifiers: Vec<SmolStr>,
    /// The visibility written before the cursor.
    pub(crate) visibility: Option<Visibility>,
    /// Java: an `@Override` annotation is already there.
    pub(crate) annotated: bool,
    /// The overriding declaration is in a Java interface, which needs
    /// `default` for a body.
    pub(crate) interface: bool,
    /// Kotlin: `var` is written, which may also override a `val`.
    pub(crate) mutable: bool,
}

/// One inherited member to override.
#[derive(Copy, Clone, Debug)]
pub(crate) struct Inherited<'db> {
    pub(crate) member: MemberId<'db>,
    /// The member has no implementation to call.
    pub(crate) is_abstract: bool,
    /// An interface declares the member.
    pub(crate) from_interface: bool,
}

/// A rendered member: the stub and the signature line that names it.
pub(crate) struct Rendered {
    pub(crate) stub: MemberStub,
    pub(crate) signature: String,
    pub(crate) name: SmolStr,
}

/// The override of `inherited` in `class`, a class of the file `access`
/// reads. `None` when the member's declaration can't be read.
pub(crate) fn render<'db>(
    access: &Access<'db>,
    class: TypeId<'db>,
    inherited: Inherited<'db>,
    written: &Written,
) -> Option<Rendered> {
    let declared = Declared::read(access, inherited.member)?;
    let types = Types::new(access, class, inherited.member, &declared);
    let kotlin = access.file.language(access.db) != vlie_common::Language::Java;
    Some(if kotlin {
        kotlin_stub(&types, &declared, inherited, written)
    } else {
        java_stub(&types, &declared, inherited, written)
    })
}

/// The wider of the written visibility and the overridden one: an override
/// can't narrow it (JLS 8.4.8.3).
fn visibility(declared: Visibility, written: Option<Visibility>) -> Visibility {
    let rank = |v: Visibility| match v {
        Visibility::Public => 3,
        Visibility::Protected => 2,
        Visibility::Private => 0,
        _ => 1,
    };
    match written {
        Some(written) if rank(written) > rank(declared) => written,
        _ => declared,
    }
}

fn modifier_words(written: &Written) -> String {
    written
        .modifiers
        .iter()
        .map(|word| format!("{word} "))
        .collect()
}

fn java_stub(
    types: &Types<'_, '_>,
    declared: &Declared,
    inherited: Inherited<'_>,
    written: &Written,
) -> Rendered {
    let mut head = String::new();
    let visibility = visibility(declared.visibility, written.visibility);
    if written.interface {
        head.push_str("default ");
    } else {
        head.push_str(match visibility {
            Visibility::Public => "public ",
            Visibility::Protected => "protected ",
            _ => "",
        });
    }
    head.push_str(&modifier_words(written));
    if !declared.type_params.is_empty() {
        let params: Vec<String> = declared
            .type_params
            .iter()
            .map(|(name, bounds)| {
                let bounds: Vec<String> = bounds.iter().map(|b| types.text(b)).collect();
                match bounds.as_slice() {
                    [] => name.to_string(),
                    [only] if only == "Object" => name.to_string(),
                    _ => format!("{name} extends {}", bounds.join(" & ")),
                }
            })
            .collect();
        let _ = write!(head, "<{}> ", params.join(", "));
    }
    let returns = declared
        .returns
        .as_ref()
        .map_or_else(|| "void".to_owned(), |ty| types.text(ty));
    let names: Vec<&str> = declared.params.iter().map(|p| p.name.as_str()).collect();
    let params: Vec<String> = declared
        .params
        .iter()
        .map(|p| {
            let ty = types.text(&p.ty);
            if p.vararg {
                format!("{ty}... {}", p.name)
            } else {
                format!("{ty} {}", p.name)
            }
        })
        .collect();
    let _ = write!(head, "{returns} {}({})", declared.name, params.join(", "));
    if !declared.throws.is_empty() {
        let throws: Vec<String> = declared.throws.iter().map(|t| types.text(t)).collect();
        let _ = write!(head, " throws {}", throws.join(", "));
    }
    let body = if inherited.is_abstract || inherited.from_interface {
        "throw new UnsupportedOperationException();".to_owned()
    } else {
        let call = format!("super.{}({});", declared.name, names.join(", "));
        if returns == "void" {
            call
        } else {
            format!("return {call}")
        }
    };
    let mut lines = Vec::new();
    if !written.annotated {
        let annotation = if types.override_is_shadowed() {
            "@java.lang.Override"
        } else {
            "@Override"
        };
        lines.push((0, annotation.to_owned()));
    }
    lines.push((0, format!("{head} {{")));
    lines.push((1, body));
    let selected = lines.len() - 1;
    lines.push((0, "}".to_owned()));
    Rendered {
        stub: MemberStub { lines, selected },
        signature: head,
        name: declared.name.clone(),
    }
}

fn kotlin_stub(
    types: &Types<'_, '_>,
    declared: &Declared,
    inherited: Inherited<'_>,
    written: &Written,
) -> Rendered {
    let mut head = String::new();
    head.push_str(match visibility(declared.visibility, written.visibility) {
        Visibility::Protected => "protected ",
        Visibility::Internal => "internal ",
        _ => "",
    });
    head.push_str(&modifier_words(written));
    head.push_str("override ");
    let quoted = |name: &str| crate::rename::kotlin_quoted(name).unwrap_or_else(|| name.to_owned());
    let receiver = declared.receiver.as_ref().map(|ty| {
        let text = types.text(ty);
        if matches!(ty.unannotated(), vlie_def::TypeRef::Function { .. }) {
            format!("({text}).")
        } else {
            format!("{text}.")
        }
    });
    let receiver = receiver.unwrap_or_default();
    let name = quoted(&declared.name);
    let abstract_body = "TODO(\"Not yet implemented\")";
    let can_call_super =
        !inherited.is_abstract && !inherited.from_interface && declared.receiver.is_none();
    let mut lines = Vec::new();
    if let Some(inherited_var) = declared.property {
        let is_var = inherited_var || written.mutable;
        let ty = declared
            .returns
            .as_ref()
            .map_or_else(|| "Any?".to_owned(), |ty| types.text(ty));
        head.push_str(if is_var { "var " } else { "val " });
        let _ = write!(head, "{receiver}{name}: {ty}");
        lines.push((0, head.clone()));
        let get = if can_call_super {
            format!("super.{name}")
        } else {
            abstract_body.to_owned()
        };
        lines.push((1, format!("get() = {get}")));
        let selected = lines.len() - 1;
        if is_var {
            // A `val` has no setter to call.
            let set = if can_call_super && inherited_var {
                format!("super.{name} = value")
            } else {
                abstract_body.to_owned()
            };
            lines.push((1, format!("set(value) {{ {set} }}")));
        }
        return Rendered {
            stub: MemberStub { lines, selected },
            signature: head,
            name: declared.name.clone(),
        };
    }
    if declared.modifiers.contains(Modifiers::SUSPEND) {
        head.push_str("suspend ");
    }
    head.push_str("fun ");
    // A parameter with several bounds writes them in a `where` clause.
    let mut constraints: Vec<String> = Vec::new();
    if !declared.type_params.is_empty() {
        let params: Vec<String> = declared
            .type_params
            .iter()
            .map(|(name, bounds)| {
                let bounds: Vec<String> = bounds
                    .iter()
                    .map(|bound| types.text(bound))
                    .filter(|bound| bound != "Any?")
                    .collect();
                match bounds.as_slice() {
                    [] => name.to_string(),
                    [only] => format!("{name} : {only}"),
                    _ => {
                        constraints.extend(bounds.iter().map(|bound| format!("{name} : {bound}")));
                        name.to_string()
                    }
                }
            })
            .collect();
        let _ = write!(head, "<{}> ", params.join(", "));
    }
    let params: Vec<String> = declared
        .params
        .iter()
        .map(|p| {
            let vararg = if p.vararg { "vararg " } else { "" };
            format!("{vararg}{}: {}", quoted(&p.name), types.text(&p.ty))
        })
        .collect();
    let _ = write!(head, "{receiver}{name}({})", params.join(", "));
    let returns = declared
        .returns
        .as_ref()
        .map(|ty| types.text(ty))
        .filter(|ty| ty != "Unit");
    if let Some(returns) = &returns {
        let _ = write!(head, ": {returns}");
    }
    if !constraints.is_empty() {
        let _ = write!(head, " where {}", constraints.join(", "));
    }
    let body = if can_call_super {
        let arguments: Vec<String> = declared
            .params
            .iter()
            .map(|p| {
                let spread = if p.vararg { "*" } else { "" };
                format!("{spread}{}", quoted(&p.name))
            })
            .collect();
        let call = format!("super.{name}({})", arguments.join(", "));
        if returns.is_some() {
            format!("return {call}")
        } else {
            call
        }
    } else {
        abstract_body.to_owned()
    };
    lines.push((0, format!("{head} {{")));
    lines.push((1, body));
    let selected = lines.len() - 1;
    lines.push((0, "}".to_owned()));
    Rendered {
        stub: MemberStub { lines, selected },
        signature: head,
        name: declared.name.clone(),
    }
}
