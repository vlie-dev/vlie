// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_binary_archives::{JdkSource, archive_version_fingerprint, detect_jdk, module_descriptor_from_class_bytes};
use vlie_binary_archives::module_descriptor::decode_jdk_descriptors;

/// Small class file whose Module attribute can repeat a long constant
/// pool name many times without growing the encoded string table.
fn module_class(
    class_name: &str,
    flags: u16,
    attributes: u16,
    requires: u16,
    required_name: &str,
) -> Vec<u8> {
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 53, 0, 8];
    let utf8 = |bytes: &mut Vec<u8>, name: &str| {
        bytes.push(1);
        bytes.extend((name.len() as u16).to_be_bytes());
        bytes.extend(name.as_bytes());
    };
    utf8(&mut bytes, class_name); // 1
    bytes.extend([7, 0, 1]); // 2, this class
    utf8(&mut bytes, "Module"); // 3
    utf8(&mut bytes, "m"); // 4
    bytes.extend([19, 0, 4]); // 5, module name
    utf8(&mut bytes, required_name); // 6
    bytes.extend([19, 0, 6]); // 7, required module
    for word in [flags, 2, 0, 0, 0, 0, attributes] {
        bytes.extend(word.to_be_bytes());
    }
    let mut module = Vec::new();
    for word in [5u16, 0, 0, requires] {
        module.extend(word.to_be_bytes());
    }
    for _ in 0..requires {
        module.extend([0, 7, 0, 0, 0, 0]);
    }
    module.extend([0; 8]); // exports, opens, uses, provides counts
    for _ in 0..attributes {
        bytes.extend(3u16.to_be_bytes());
        bytes.extend((module.len() as u32).to_be_bytes());
        bytes.extend(&module);
    }
    bytes
}

#[test]
fn only_a_single_module_attribute_of_module_info_defines_a_descriptor() {
    let valid = module_class("module-info", 0x8000, 1, 0, "java.base");
    assert_eq!(
        module_descriptor_from_class_bytes(&valid)
            .unwrap()
            .name,
        "m"
    );
    let no_flag = module_class("module-info", 0, 1, 0, "java.base");
    let wrong_name = module_class("Other", 0x8000, 1, 0, "java.base");
    let repeated = module_class("module-info", 0x8000, 2, 0, "java.base");
    assert_eq!(
        [no_flag, wrong_name, repeated]
            .map(|bytes| module_descriptor_from_class_bytes(&bytes).is_none()),
        [true; 3]
    );
}

#[test]
fn repeated_pool_names_cannot_expand_a_module_descriptor_without_bound() {
    let name = "x".repeat(32 * 1024);
    let bytes = module_class("module-info", 0x8000, 1, 2050, &name);
    assert!(module_descriptor_from_class_bytes(&bytes).is_none());
}

/// `Module` attribute decoding preserves unqualified and qualified `opens`,
/// `uses`, and `provides ... with ...` directives alongside `requires` and
/// `exports`.
#[test]
fn decodes_opens_uses_and_provides_from_jdk_descriptors() {
    let JdkSource::JImage { path } = detect_jdk() else {
        vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
        return;
    };
    let hash = archive_version_fingerprint(&path);
    let decoded = decode_jdk_descriptors(&path, None, hash);
    assert!(decoded.complete);
    assert_eq!(
        decoded
            .identity
            .as_ref()
            .map(|identity| *identity.as_bytes()),
        Some(hash)
    );
    let descriptors = decoded.descriptors;
    let find = |name: &str| {
        descriptors
            .iter()
            .find(|d| d.name == name)
            .unwrap_or_else(|| panic!("expected JDK module {name}"))
    };

    let unsupported = find("jdk.unsupported");
    assert!(
        unsupported
            .opens
            .iter()
            .any(|o| o.package == "sun.misc" && o.targets.is_empty()),
        "jdk.unsupported must open sun.misc to all: {:?}",
        unsupported.opens
    );

    let desktop = find("java.desktop");
    assert!(
        desktop.opens.iter().any(|o| {
            o.package == "javax.swing.plaf.basic"
                && o.targets.iter().any(|t| t == "jdk.jconsole")
        }),
        "java.desktop must carry qualified opens to jdk.jconsole: {:?}",
        desktop.opens
    );

    let sql = find("java.sql");
    assert!(
        sql.uses.iter().any(|u| u == "java.sql.Driver"),
        "java.sql must use java.sql.Driver: {:?}",
        sql.uses
    );

    let base = find("java.base");
    assert!(
        base.provides.iter().any(|p| {
            p.service == "java.nio.file.spi.FileSystemProvider"
                && p.implementations
                    .iter()
                    .any(|i| i == "jdk.internal.jrtfs.JrtFileSystemProvider")
        }),
        "java.base must provide FileSystemProvider: {:?}",
        base.provides
    );
}
