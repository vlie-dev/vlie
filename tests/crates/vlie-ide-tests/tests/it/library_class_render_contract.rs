// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_ide_declaration_rendering::library::render::render_java;

/// javac's `--release 17` output for an interface with a default, a
/// static, a private and an abstract method (`vlie-binary-library-tests` fixture).
const INTERFACE: &[u8] = include_bytes!(
    "../../../vlie-binary-library-tests/tests/fixtures/iface/I.class"
);

#[test]
fn a_bytecode_default_method_renders_default() {
    let stub = vlie_class_file::parse_class_from_bytes(INTERFACE).unwrap();
    let text = render_java(&stub, &[]);
    assert!(text.contains("default void m() {}"), "{text}");
    assert!(!text.contains("default void a("), "{text}");
    assert!(!text.contains("default void s("), "{text}");
}
