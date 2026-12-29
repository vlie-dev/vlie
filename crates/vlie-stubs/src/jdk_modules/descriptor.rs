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

/// The descriptor a `module-info` class file states, or `None` when the
/// bytes hold no `Module` attribute.
pub fn module_descriptor_from_class_bytes(bytes: &[u8]) -> Option<ModuleDescriptor> {
    let class_file = crate::class_parser::read_class(bytes).ok()?;
    let dotted = |internal: &str| SmolStr::new(internal.replace('/', "."));
    let mut descriptor = None;
    let mut packages = Vec::new();
    let deprecation = crate::class_parser::deprecation(&class_file.attributes);
    let mut not_resolved_by_default = false;
    for attr in &class_file.attributes {
        match &attr.data {
            cafebabe::attributes::AttributeData::Other(data)
                if attr.name.as_ref() == "ModuleResolution" =>
            {
                not_resolved_by_default = data.get(..2).is_some_and(|b| {
                    u16::from_be_bytes([b[0], b[1]]) & DO_NOT_RESOLVE_BY_DEFAULT != 0
                });
            }
            cafebabe::attributes::AttributeData::Module(module) => {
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
                packages = names.iter().map(|p| dotted(p.as_ref())).collect();
            }
            _ => {}
        }
    }
    descriptor.map(|d| ModuleDescriptor {
        packages,
        deprecation,
        not_resolved_by_default,
        ..d
    })
}

#[cfg(test)]
mod tests {
    use super::super::read_jimage_descriptors;

    /// `Module` attribute decoding preserves unqualified and qualified `opens`,
    /// `uses`, and `provides ... with ...` directives alongside `requires` and
    /// `exports`.
    #[test]
    fn decodes_opens_uses_and_provides_from_jdk_descriptors() {
        let crate::JdkSource::JImage { path } = crate::detect_jdk() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let descriptors = read_jimage_descriptors(&path);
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
