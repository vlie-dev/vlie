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
pub(crate) mod semantic;
#[cfg(test)]
mod shadowing_tests;
#[cfg(test)]
mod tests;
mod types;

use std::fmt::Write as _;

use smol_str::{SmolStr, format_smolstr};
use vlie_def::{Modifiers, Visibility};
use vlie_hir::{DefKind, MemberId};
use vlie_salsa::TypeId;

use crate::access::Access;
use crate::rename::kotlin_name;

pub(crate) use self::declared::Declared;
use self::declared::Param;
use self::types::Types;
pub(crate) use self::types::inherited_type;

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
#[derive(Copy, Clone)]
pub(crate) struct Inherited<'db> {
    pub(crate) member: MemberId<'db>,
    /// The member has no implementation to call.
    pub(crate) is_abstract: bool,
    /// An interface declares the member.
    pub(crate) from_interface: bool,
    /// What a Java method is to Kotlin, where a Kotlin type stands for a Java
    /// class that declares it: a property for `Collection.size()`.
    pub(crate) mapped: Option<DefKind<'db>>,
}

impl Inherited<'_> {
    /// Whether Kotlin reads the Java method as a property.
    pub(crate) fn is_property(&self) -> bool {
        matches!(self.mapped, Some(DefKind::Property(_)))
    }
}

/// A rendered member: the stub and the signature line that names it.
pub(crate) struct Rendered {
    pub(crate) stub: MemberStub,
    pub(crate) signature: String,
    pub(crate) name: SmolStr,
}

/// The override of `inherited` in `class`, a class of the file `access`
/// reads. `None` when the member's declaration can't be read, or the file
/// can't write its name.
pub(crate) fn render<'db>(
    access: &Access<'db>,
    class: TypeId<'db>,
    inherited: Inherited<'db>,
    written: &Written,
) -> Option<Rendered> {
    let read = |member| {
        let declared = Declared::read(access, member)?;
        let types = Types::new(access, class, member, &declared);
        Some((declared, types))
    };
    let (mut declared, mut types) = read(inherited.member)?;
    // The Kotlin declaration is the one to override. Its parameters and its
    // mutable collections differ from the Java ones. A Java class can narrow
    // the result to another class, though.
    if let Some(DefKind::Property(mapped) | DefKind::Function(mapped)) = inherited.mapped {
        let mapped = read(mapped)?;
        if narrows(access, (&declared, &types), (&mapped.0, &mapped.1)) {
            declared.name = mapped.0.name;
            declared.property = mapped.0.property;
        } else {
            (declared, types) = mapped;
        }
    }
    let language = access.file.language(access.db);
    let kotlin = language != vlie_common::Language::Java;
    // A Kotlin function that takes a value class has a JVM name Java can't write.
    if !kotlin && !crate::rename::is_identifier(&declared.name, language) {
        return None;
    }
    Some(if kotlin {
        kotlin_stub(&types, &declared, inherited, written)
    } else {
        java_stub(&types, &declared, inherited, written)
    })
}

/// Whether the Java member `java` has another class as its result than the
/// Kotlin member `kotlin` that it is, as `NavigableSet` for the `keys` of a map.
fn narrows<'db>(
    access: &Access<'db>,
    java: (&Declared, &Types<'_, 'db>),
    kotlin: (&Declared, &Types<'_, 'db>),
) -> bool {
    let class = |(declared, types): (&Declared, &Types<'_, 'db>)| {
        declared.returns.as_ref().and_then(|ty| types.class_of(ty))
    };
    let (db, platform) = (access.db, access.view.target_platform(access.db));
    class(java)
        .zip(class(kotlin))
        .is_some_and(|(java, kotlin)| !vlie_def::same_mapped_type(db, platform, java, kotlin))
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
    let type_params: Vec<String> = types
        .type_params(declared)
        .into_iter()
        .map(|(name, bounds)| match bounds.as_slice() {
            [] => name,
            _ => format!("{name} extends {}", bounds.join(" & ")),
        })
        .collect();
    if !type_params.is_empty() {
        let _ = write!(head, "<{}> ", type_params.join(", "));
    }
    let returns = declared
        .returns
        .as_ref()
        .map_or_else(|| "void".to_owned(), |ty| types.text(ty));
    let names = java_names(&declared.params);
    let params: Vec<String> = declared
        .params
        .iter()
        .zip(&names)
        .map(|(p, name)| {
            let dots = if p.vararg { "..." } else { "" };
            format!("{}{dots} {name}", types.text(&p.ty))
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
        if declared.returns.is_none() {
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

/// The names Java code gives `params`: the declared ones, and one of its own
/// for a name Java can't write, such as a Kotlin parameter's `default`.
fn java_names(params: &[Param]) -> Vec<SmolStr> {
    let java = |name: &str| crate::rename::is_identifier(name, vlie_common::Language::Java);
    let mut names: Vec<SmolStr> = params.iter().map(|p| p.name.clone()).collect();
    for at in 0..names.len() {
        if java(&names[at]) {
            continue;
        }
        let suffixed = format!("{}Value", names[at]);
        let base = if java(&suffixed) { &suffixed } else { "value" };
        let mut name = SmolStr::new(base);
        let mut next = 2_u32;
        while names.contains(&name) {
            name = format_smolstr!("{base}{next}");
            next += 1;
        }
        names[at] = name;
    }
    names
}

const KOTLIN_TODO: &str = "TODO(\"Not yet implemented\")";

/// The modifiers of a Kotlin override, through `override`.
fn kotlin_modifiers(declared: &Declared, written: &Written) -> String {
    let widest = visibility(declared.visibility, written.visibility);
    let visibility = match widest {
        Visibility::Protected => "protected ",
        Visibility::Internal => "internal ",
        // An override without a visibility has the inherited one.
        Visibility::Public if declared.visibility != Visibility::Public => "public ",
        _ => "",
    };
    format!("{visibility}{}override ", modifier_words(written))
}

/// The type parameter list of a Kotlin declaration, with the space after
/// it, and its `where` clause, with the space before it. A parameter with
/// several bounds writes them in the clause.
fn kotlin_type_params(types: &Types<'_, '_>, declared: &Declared) -> (String, String) {
    let mut constraints: Vec<String> = Vec::new();
    let params: Vec<String> = types
        .type_params(declared)
        .into_iter()
        .map(|(name, bounds)| match bounds.as_slice() {
            [] => name,
            [only] => format!("{name} : {only}"),
            _ => {
                constraints.extend(bounds.iter().map(|bound| format!("{name} : {bound}")));
                name
            }
        })
        .collect();
    let list = if params.is_empty() {
        String::new()
    } else {
        format!("<{}> ", params.join(", "))
    };
    let clause = if constraints.is_empty() {
        String::new()
    } else {
        format!(" where {}", constraints.join(", "))
    };
    (list, clause)
}

/// The line that declares a Kotlin member's context parameters.
fn kotlin_context(types: &Types<'_, '_>, declared: &Declared) -> Option<(u8, String)> {
    let params: Vec<String> = declared
        .context
        .iter()
        .map(|(name, ty)| format!("{}: {}", kotlin_name(name), types.text(ty)))
        .collect();
    (!params.is_empty()).then(|| (0, format!("context({})", params.join(", "))))
}

/// The receiver of a Kotlin member extension, with the dot after it.
fn kotlin_receiver(types: &Types<'_, '_>, declared: &Declared) -> String {
    declared.receiver.as_ref().map_or_else(String::new, |ty| {
        let text = types.text(ty);
        if matches!(ty.unannotated(), vlie_def::TypeRef::Function { .. }) {
            format!("({text}).")
        } else {
            format!("{text}.")
        }
    })
}

/// Whether the override can call the member it overrides, which `super`
/// can't do for a member extension.
fn kotlin_calls_super(declared: &Declared, inherited: Inherited<'_>) -> bool {
    !inherited.is_abstract && !inherited.from_interface && declared.receiver.is_none()
}

fn kotlin_property(
    types: &Types<'_, '_>,
    declared: &Declared,
    inherited: Inherited<'_>,
    written: &Written,
    inherited_var: bool,
) -> Rendered {
    let is_var = inherited_var || written.mutable;
    let ty = declared
        .returns
        .as_ref()
        .map_or_else(|| types.text(&types::any()), |ty| types.text(ty));
    let name = kotlin_name(&declared.name);
    let (type_params, constraints) = kotlin_type_params(types, declared);
    let head = format!(
        "{}{} {type_params}{}{name}: {ty}{constraints}",
        kotlin_modifiers(declared, written),
        if is_var { "var" } else { "val" },
        kotlin_receiver(types, declared),
    );
    let calls_super = kotlin_calls_super(declared, inherited);
    let mut lines: Vec<(u8, String)> = kotlin_context(types, declared).into_iter().collect();
    lines.push((0, head.clone()));
    let get = if calls_super {
        format!("super.{name}")
    } else {
        KOTLIN_TODO.to_owned()
    };
    lines.push((1, format!("get() = {get}")));
    let selected = lines.len() - 1;
    if is_var {
        // A `val` has no setter to call.
        let set = if calls_super && inherited_var {
            format!("super.{name} = value")
        } else {
            KOTLIN_TODO.to_owned()
        };
        lines.push((1, format!("set(value) {{ {set} }}")));
    }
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
    if let Some(inherited_var) = declared.property {
        return kotlin_property(types, declared, inherited, written, inherited_var);
    }
    let name = kotlin_name(&declared.name);
    let (type_params, constraints) = kotlin_type_params(types, declared);
    let params: Vec<String> = declared
        .params
        .iter()
        .map(|p| {
            let vararg = if p.vararg { "vararg " } else { "" };
            let ty = if declared.is_java_equals() && types.is_root_class(&p.ty) {
                types.text(&types::nullable(&p.ty))
            } else {
                types.text(&p.ty)
            };
            format!("{vararg}{}: {ty}", kotlin_name(&p.name))
        })
        .collect();
    let returns = declared
        .returns
        .as_ref()
        .filter(|ty| !types.is_unit(ty))
        .map(|ty| types.text(ty));
    let suspend = if declared.modifiers.contains(Modifiers::SUSPEND) {
        "suspend "
    } else {
        ""
    };
    let mut head = format!(
        "{}{suspend}fun {type_params}{}{name}({})",
        kotlin_modifiers(declared, written),
        kotlin_receiver(types, declared),
        params.join(", "),
    );
    if let Some(returns) = &returns {
        let _ = write!(head, ": {returns}");
    }
    head.push_str(&constraints);
    let body = if kotlin_calls_super(declared, inherited) {
        let arguments: Vec<String> = declared
            .params
            .iter()
            .map(|p| {
                let spread = if p.vararg { "*" } else { "" };
                format!("{spread}{}", kotlin_name(&p.name))
            })
            .collect();
        let call = format!("super.{name}({})", arguments.join(", "));
        if returns.is_some() {
            format!("return {call}")
        } else {
            call
        }
    } else {
        KOTLIN_TODO.to_owned()
    };
    let mut lines: Vec<(u8, String)> = kotlin_context(types, declared).into_iter().collect();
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
