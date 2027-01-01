// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Owned JPMS directives decoded from the module class file (JVMS 4.7.25).

use smol_str::SmolStr;

/// One `requires` directive of a module descriptor.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct ModuleRequires {
    /// The required module's name.
    pub name: SmolStr,
    /// `requires transitive`: a module reading this one reads the required
    /// module too (JLS 7.7.1).
    pub transitive: bool,
    /// `requires static`: required at compile time only.
    pub is_static: bool,
}

/// One `exports` directive of a module descriptor.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct ModuleExports {
    /// The exported package, dot-separated.
    pub package: SmolStr,
    /// The modules a qualified export names; empty for an export to all.
    pub targets: Vec<SmolStr>,
}

/// One `opens` directive of a module descriptor.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct ModuleOpens {
    /// The opened package, dot-separated.
    pub package: SmolStr,
    /// The modules a qualified `opens` names; empty for an open to all.
    pub targets: Vec<SmolStr>,
}

/// One `provides ... with ...` directive of a module descriptor.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct ModuleProvides {
    /// The service interface or class, dot-separated.
    pub service: SmolStr,
    /// The provider implementations, dot-separated.
    pub implementations: Vec<SmolStr>,
}

/// A JDK or explicit JAR module's descriptor, as its `Module` attribute
/// states it.
#[derive(
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct ModuleDescriptor {
    /// The module's name.
    pub name: SmolStr,
    /// Its `requires` directives, in declaration order.
    pub requires: Vec<ModuleRequires>,
    /// Its `exports` directives, in declaration order.
    pub exports: Vec<ModuleExports>,
    /// Its `opens` directives, in declaration order.
    pub opens: Vec<ModuleOpens>,
    /// The services its `uses` directives name, dot-separated, in declaration
    /// order.
    pub uses: Vec<SmolStr>,
    /// Its `provides` directives, in declaration order.
    pub provides: Vec<ModuleProvides>,
    /// Every package the module holds, dot-separated, from its
    /// `ModulePackages` attribute.
    pub packages: Vec<SmolStr>,
    /// Whether the module is `@Deprecated`, and for removal, from its
    /// `RuntimeVisibleAnnotations`, which javac's `ClassReader` turns into
    /// the module symbol's deprecation flags.
    pub deprecation: crate::Deprecation,
    /// Whether its `ModuleResolution` attribute sets
    /// `DO_NOT_RESOLVE_BY_DEFAULT`, which keeps an incubator module out of
    /// the unnamed module's default roots (`Modules.setupAllModules`).
    pub not_resolved_by_default: bool,
}

/// `ModuleResolution`'s `DO_NOT_RESOLVE_BY_DEFAULT` flag (JDK's
/// `jdk.internal.module.ModuleResolution`).
const DO_NOT_RESOLVE_BY_DEFAULT: u16 = 0x0001;

/// A malformed descriptor can repeatedly name one long constant-pool string.
/// Bound its expanded owned names and their slots before copying them.
const MAX_DESCRIPTOR_NAME_BYTES: usize = 64 << 20;

fn charge_names<'a>(remaining: &mut usize, names: impl Iterator<Item = &'a str>) -> Option<()> {
    for name in names {
        *remaining =
            remaining.checked_sub(name.len().saturating_add(std::mem::size_of::<SmolStr>()))?;
    }
    Some(())
}

/// The descriptor a `module-info` class file states, or `None` when the
/// bytes do not hold a valid module descriptor.
pub fn module_descriptor_from_class_bytes(bytes: &[u8]) -> Option<ModuleDescriptor> {
    let class_file = crate::class_parser::read_class(bytes).ok()?;
    if !class_file
        .access_flags
        .contains(cafebabe::ClassAccessFlags::MODULE)
        || &*class_file.this_class != "module-info"
    {
        return None;
    }
    let mut remaining = MAX_DESCRIPTOR_NAME_BYTES;
    let dotted = |internal: &str| SmolStr::new(internal.replace('/', "."));
    let mut descriptor = None;
    let mut packages = None;
    let deprecation = crate::class_parser::deprecation(&class_file.attributes);
    let mut not_resolved_by_default = None;
    for attr in &class_file.attributes {
        match &attr.data {
            cafebabe::attributes::AttributeData::Other(data)
                if attr.name.as_ref() == "ModuleResolution" =>
            {
                if data.len() != 2 || not_resolved_by_default.is_some() {
                    return None;
                }
                not_resolved_by_default =
                    Some(u16::from_be_bytes([data[0], data[1]]) & DO_NOT_RESOLVE_BY_DEFAULT != 0);
            }
            cafebabe::attributes::AttributeData::Module(module) => {
                if descriptor.is_some() {
                    return None;
                }
                charge_names(&mut remaining, std::iter::once(module.name.as_ref()))?;
                charge_names(
                    &mut remaining,
                    module.requires.iter().map(|r| r.name.as_ref()),
                )?;
                charge_names(
                    &mut remaining,
                    module.exports.iter().flat_map(|e| {
                        std::iter::once(e.package_name.as_ref())
                            .chain(e.exports_to.iter().map(|t| t.as_ref()))
                    }),
                )?;
                charge_names(
                    &mut remaining,
                    module.opens.iter().flat_map(|o| {
                        std::iter::once(o.package_name.as_ref())
                            .chain(o.opens_to.iter().map(|t| t.as_ref()))
                    }),
                )?;
                charge_names(&mut remaining, module.uses.iter().map(|u| u.as_ref()))?;
                charge_names(
                    &mut remaining,
                    module.provides.iter().flat_map(|p| {
                        std::iter::once(p.service_interface_name.as_ref())
                            .chain(p.provides_with.iter().map(|i| i.as_ref()))
                    }),
                )?;
                descriptor = Some(ModuleDescriptor {
                    name: SmolStr::new(module.name.as_ref()),
                    requires: module
                        .requires
                        .iter()
                        .map(|r| ModuleRequires {
                            name: SmolStr::new(r.name.as_ref()),
                            transitive: r
                                .flags
                                .contains(cafebabe::attributes::ModuleRequiresFlags::TRANSITIVE),
                            is_static: r
                                .flags
                                .contains(cafebabe::attributes::ModuleRequiresFlags::STATIC_PHASE),
                        })
                        .collect(),
                    exports: module
                        .exports
                        .iter()
                        .map(|e| ModuleExports {
                            package: dotted(e.package_name.as_ref()),
                            targets: e
                                .exports_to
                                .iter()
                                .map(|t| SmolStr::new(t.as_ref()))
                                .collect(),
                        })
                        .collect(),
                    opens: module
                        .opens
                        .iter()
                        .map(|o| ModuleOpens {
                            package: dotted(o.package_name.as_ref()),
                            targets: o
                                .opens_to
                                .iter()
                                .map(|t| SmolStr::new(t.as_ref()))
                                .collect(),
                        })
                        .collect(),
                    uses: module.uses.iter().map(|u| dotted(u.as_ref())).collect(),
                    provides: module
                        .provides
                        .iter()
                        .map(|p| ModuleProvides {
                            service: dotted(p.service_interface_name.as_ref()),
                            implementations: p
                                .provides_with
                                .iter()
                                .map(|i| dotted(i.as_ref()))
                                .collect(),
                        })
                        .collect(),
                    packages: Vec::new(),
                    deprecation: crate::Deprecation::None,
                    not_resolved_by_default: false,
                });
            }
            cafebabe::attributes::AttributeData::ModulePackages(names) => {
                if packages.is_some() {
                    return None;
                }
                charge_names(&mut remaining, names.iter().map(|p| p.as_ref()))?;
                packages = Some(names.iter().map(|p| dotted(p.as_ref())).collect());
            }
            _ => {}
        }
    }
    descriptor.map(|d| ModuleDescriptor {
        packages: packages.unwrap_or_default(),
        deprecation,
        not_resolved_by_default: not_resolved_by_default.unwrap_or_default(),
        ..d
    })
}

#[cfg(test)]
mod tests {
    use super::super::read_jimage_descriptors_with_hash;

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
            super::module_descriptor_from_class_bytes(&valid)
                .unwrap()
                .name,
            "m"
        );
        let no_flag = module_class("module-info", 0, 1, 0, "java.base");
        let wrong_name = module_class("Other", 0x8000, 1, 0, "java.base");
        let repeated = module_class("module-info", 0x8000, 2, 0, "java.base");
        assert_eq!(
            [no_flag, wrong_name, repeated]
                .map(|bytes| super::module_descriptor_from_class_bytes(&bytes).is_none()),
            [true; 3]
        );
    }

    #[test]
    fn repeated_pool_names_cannot_expand_a_module_descriptor_without_bound() {
        let name = "x".repeat(32 * 1024);
        let bytes = module_class("module-info", 0x8000, 1, 2050, &name);
        assert!(super::module_descriptor_from_class_bytes(&bytes).is_none());
    }

    /// `Module` attribute decoding preserves unqualified and qualified `opens`,
    /// `uses`, and `provides ... with ...` directives alongside `requires` and
    /// `exports`.
    #[test]
    fn decodes_opens_uses_and_provides_from_jdk_descriptors() {
        let crate::JdkSource::JImage { path } = crate::detect_jdk() else {
            vlie_fixtures::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let hash = crate::archive_version_fingerprint(&path);
        let decoded = read_jimage_descriptors_with_hash(&path, hash);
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
}
