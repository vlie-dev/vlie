// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Peers of different builds talk at a version of the IPC protocol, so a change
//! of a message type needs a new one (`SPC-0755`, `REQ-6222`). This reads the
//! types out of the sources and compares them with what each version had.

use std::path::Path;

use quote::ToTokens as _;
use syn::{Attribute, Item, Visibility, parse_quote};

/// Every wire version and the digest of its message types, oldest first. A
/// change of the types appends a row at a new `IPC_PROTOCOL_VERSION`; a row
/// that is here stays.
const HISTORY: &[(u32, u64)] = &[
    (2, 0x34aa_4c8f_3e54_f1b1),
    (3, 0x98a4_efb4_dc2d_99a7),
    (4, 0xff18_c0e9_a216_6525),
    (5, 0x54e2_2b99_7cdb_cc83),
    (6, 0x4d66_3fb1_1685_3c85),
    (7, 0x7a86_6a82_2e2c_0f25),
    (8, 0x0a48_c63e_a5eb_5e83),
    (9, 0xb191_8389_4749_a294),
];

/// The sources that declare what travels between a client and a daemon.
const SOURCES: &[&str] = &[
    "crates/base/vlie-ipc/src/wire.rs",
    "src/daemon.rs",
    "src/daemon/os_text.rs",
];

/// Types that travel by name rather than through serde.
const NAMED: &[&str] = &["Method"];

#[test]
fn a_change_of_the_message_types_takes_a_new_protocol_version() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut types = Vec::new();
    for source in SOURCES {
        let text = std::fs::read_to_string(root.join(source)).expect(source);
        collect(syn::parse_file(&text).expect(source).items, &mut types);
    }
    types.sort();
    let digest = xxhash_rust::xxh3::xxh3_64(types.join("\n").as_bytes());

    assert!(
        HISTORY.windows(2).all(|rows| rows[0].0 < rows[1].0),
        "the versions rise"
    );
    let &(version, recorded) = HISTORY.last().expect("a version");
    assert_eq!(
        version,
        vlie_ipc::IPC_PROTOCOL_VERSION,
        "the newest row is this build's version"
    );
    assert_eq!(
        digest, recorded,
        "the IPC message types changed: raise IPC_PROTOCOL_VERSION in vlie-ipc \
         and append ({version} + 1, {digest:#x}) to HISTORY"
    );
}

/// The declarations among `items` that travel, without documentation or
/// Rust visibility changes. Keep the visibility spelling of the version 9
/// fingerprint so that its historical digest continues to identify the
/// same wire layout after the crates and tests move.
fn collect(items: Vec<Item>, types: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Struct(mut declared) if travels(&declared.ident, &declared.attrs) => {
                undocumented(&mut declared.attrs);
                declared.vis = wire_visibility(&declared.ident);
                for field in &mut declared.fields {
                    undocumented(&mut field.attrs);
                    field.vis = if field.ident.is_some() && declared.ident != "Hello" {
                        parse_quote!(pub)
                    } else {
                        Visibility::Inherited
                    };
                }
                types.push(declared.into_token_stream().to_string());
            }
            Item::Enum(mut declared) if travels(&declared.ident, &declared.attrs) => {
                undocumented(&mut declared.attrs);
                declared.vis = wire_visibility(&declared.ident);
                for variant in &mut declared.variants {
                    undocumented(&mut variant.attrs);
                    for field in &mut variant.fields {
                        undocumented(&mut field.attrs);
                    }
                }
                types.push(declared.into_token_stream().to_string());
            }
            Item::Mod(module) => {
                if let Some((_, items)) = module.content
                    && module.ident != "tests"
                {
                    collect(items, types);
                }
            }
            _ => {}
        }
    }
}

/// Canonical declaration visibility, retaining the spelling used by the
/// original history. Every other wire type used `pub` in version 9.
fn wire_visibility(name: &syn::Ident) -> Visibility {
    match name.to_string().as_str() {
        "Hello" | "Handshake" => parse_quote!(pub(crate)),
        "Text" => Visibility::Inherited,
        _ => parse_quote!(pub),
    }
}

fn travels(name: &syn::Ident, attributes: &[Attribute]) -> bool {
    NAMED.iter().any(|named| name == named)
        || attributes.iter().any(|attribute| {
            attribute.path().is_ident("derive") && {
                let derived = attribute.meta.to_token_stream().to_string();
                derived.contains("Serialize") || derived.contains("Deserialize")
            }
        })
}

fn undocumented(attributes: &mut Vec<Attribute>) {
    attributes.retain(|attribute| attribute.path().is_ident("serde"));
}

#[test]
fn documentation_does_not_count_and_a_field_does() {
    let read = |source: &str| {
        let mut types = Vec::new();
        collect(syn::parse_file(source).expect("Rust").items, &mut types);
        types
    };
    let before = read("#[derive(Serialize)] struct A { b: u32 }");
    assert_eq!(before.len(), 1);
    assert_eq!(
        read("/// Docs.\n#[derive(Serialize)] struct A { /// More.\n b: u32 }"),
        before
    );
    assert_eq!(
        read("#[derive(Serialize)] pub(crate) struct A { pub b: u32 }"),
        before
    );
    assert_eq!(
        read("#[derive(Serialize)] pub(crate) enum Text { Unicode(String) }"),
        read("#[derive(Serialize)] pub enum Text { Unicode(String) }")
    );
    assert_ne!(read("#[derive(Serialize)] struct A { b: u64 }"), before);
    assert_ne!(
        read("#[derive(Serialize)] struct A { b: u32, c: u8 }"),
        before
    );
}
