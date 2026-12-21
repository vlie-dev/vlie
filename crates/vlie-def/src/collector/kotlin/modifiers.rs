// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Kotlin modifier extraction.

use rowan::NodeOrToken;
use vlie_common::SyntaxKind;
use vlie_parser::SyntaxNode;

use crate::collector::{Modifiers, Visibility, child_node};

pub(super) fn kt_modifiers(node: &SyntaxNode) -> (Visibility, Modifiers) {
    let Some(ml) = child_node(node, SyntaxKind::KT_MODIFIER_LIST) else {
        return (Visibility::Public, Modifiers::EMPTY);
    };

    let mut vis = Visibility::Public;
    let mut mods = Modifiers::EMPTY;
    let mut written = false;

    for child in ml.children_with_tokens() {
        if let NodeOrToken::Token(t) = child {
            match t.kind() {
                SyntaxKind::KT_FUN_KW => mods |= Modifiers::FUN,
                SyntaxKind::IDENT => match t.text() {
                    "public" => (vis, written) = (Visibility::Public, true),
                    "private" => (vis, written) = (Visibility::Private, true),
                    "protected" => (vis, written) = (Visibility::Protected, true),
                    "internal" => (vis, written) = (Visibility::Internal, true),
                    "abstract" => mods |= Modifiers::ABSTRACT,
                    "final" => mods |= Modifiers::FINAL,
                    "open" => mods |= Modifiers::OPEN,
                    "override" => mods |= Modifiers::OVERRIDE,
                    "lateinit" => mods |= Modifiers::LATEINIT,
                    "tailrec" => mods |= Modifiers::TAILREC,
                    "inline" => mods |= Modifiers::INLINE,
                    "noinline" => mods |= Modifiers::NOINLINE,
                    "crossinline" => mods |= Modifiers::CROSSINLINE,
                    "reified" => mods |= Modifiers::REIFIED,
                    "suspend" => mods |= Modifiers::SUSPEND,
                    "external" => mods |= Modifiers::EXTERNAL,
                    "actual" => mods |= Modifiers::ACTUAL,
                    "expect" => mods |= Modifiers::EXPECT,
                    "inner" => mods |= Modifiers::INNER,
                    "const" => mods |= Modifiers::CONST,
                    "vararg" => mods |= Modifiers::VARARG,
                    "operator" => mods |= Modifiers::OPERATOR,
                    "infix" => mods |= Modifiers::INFIX,
                    "data" => mods |= Modifiers::DATA,
                    "sealed" => mods |= Modifiers::SEALED,
                    "value" => mods |= Modifiers::VALUE,
                    "annotation" => mods |= Modifiers::ANNOTATION,
                    "enum" => mods |= Modifiers::ENUM,
                    "companion" => mods |= Modifiers::COMPANION,
                    _ => {}
                },
                _ => {}
            }
        }
    }
    // An override that writes no visibility takes the overridden member's,
    // which the item tree, reading one file, can't name (ADR-0696).
    if mods.contains(Modifiers::OVERRIDE) && !written {
        mods |= Modifiers::INHERITED_VISIBILITY;
    }
    (vis, mods)
}
