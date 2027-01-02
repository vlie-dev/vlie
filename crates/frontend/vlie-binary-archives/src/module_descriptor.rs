// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JDK module descriptor decoding and archive extraction.

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use std::path::Path;
use vlie_core::ContentHash;

mod descriptor;
pub use descriptor::{
    ModuleDescriptor, ModuleExports, ModuleOpens, ModuleProvides, ModuleRequires,
    module_descriptor_from_class_bytes,
};

fn is_runtime_image(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == "modules")
}

/// Facts decoded from one image or signature archive, and whether every
/// selected descriptor was readable. A partial list remains transient.
#[derive(Default)]
pub struct DecodedDescriptors {
    pub descriptors: Vec<ModuleDescriptor>,
    pub identity: Option<ContentHash>,
    pub complete: bool,
}

impl DecodedDescriptors {
    /// A descriptor belongs to the JDK module directory that supplied it.
    /// Keep a malformed list transient without losing healthy siblings.
    fn record(&mut self, module: &str, descriptor: Option<ModuleDescriptor>) {
        match descriptor {
            Some(descriptor) if descriptor.name == module && vlie_salsa::is_java_name(module) => {
                self.descriptors.push(descriptor);
            }
            _ => self.complete = false,
        }
    }
}

/// Decode JDK module descriptors directly from `archive` at `release`.
pub fn decode_jdk_descriptors(
    archive: &Path,
    release: Option<u16>,
    hash: [u8; 16],
) -> DecodedDescriptors {
    if crate::jar::is_ct_sym_path(archive) {
        release
            .map(|release| read_ct_sym_descriptors(archive, release))
            .unwrap_or_default()
    } else if is_runtime_image(archive) {
        read_jimage_descriptors_with_hash(archive, hash)
    } else {
        DecodedDescriptors::default()
    }
}

fn read_jimage_descriptors_with_hash(image_path: &Path, hash: [u8; 16]) -> DecodedDescriptors {
    let Ok(image) = crate::jimage::JImage::open_for_hash(image_path, hash) else {
        return DecodedDescriptors::default();
    };
    let mut decoded = DecodedDescriptors {
        identity: Some(image.identity()),
        complete: true,
        ..DecodedDescriptors::default()
    };
    for name in image.names() {
        let Some((module, "module-info.class")) =
            name.strip_prefix('/').and_then(|path| path.split_once('/'))
        else {
            continue;
        };
        let descriptor = image
            .read(name)
            .ok()
            .and_then(|bytes| module_descriptor_from_class_bytes(&bytes));
        decoded.record(module, descriptor);
    }
    decoded
}

fn read_ct_sym_descriptors(ct_sym: &Path, release: u16) -> DecodedDescriptors {
    let Some(letter) = crate::jar::ct_sym_release_letter(release) else {
        return DecodedDescriptors::default();
    };
    let Ok((archive, identity)) = crate::jar::open_archive_identified(ct_sym) else {
        return DecodedDescriptors::default();
    };
    read_ct_sym_open_archive(archive, letter, identity)
}

/// Decode the descriptors of an immutable host-owned signature archive.
pub fn decode_ct_sym_bytes(bytes: std::sync::Arc<[u8]>, release: u16) -> DecodedDescriptors {
    let Some(letter) = crate::jar::ct_sym_release_letter(release) else {
        return DecodedDescriptors::default();
    };
    let identity = ContentHash::of_archive_bytes(&bytes);
    let Ok(archive) = crate::jar::open_archive_bytes(bytes) else {
        return DecodedDescriptors::default();
    };
    read_ct_sym_open_archive(archive, letter, Some(identity))
}

fn read_ct_sym_open_archive(
    mut archive: zip::ZipArchive<crate::jar::JarBytes>,
    letter: char,
    identity: Option<ContentHash>,
) -> DecodedDescriptors {
    let mut decoded = DecodedDescriptors {
        identity,
        complete: true,
        ..DecodedDescriptors::default()
    };
    // A `module-info.sig` carries no `ModulePackages` attribute, so a
    // module's packages are the ones its class entries at the release sit
    // in: `<releases>/<module>/<package path>/<Name>.sig`.
    let mut packages: FxHashMap<SmolStr, std::collections::BTreeSet<String>> = FxHashMap::default();
    // Distinct release groups can overlap. Select unique module directories
    // before opening their entries and keep the archive's declaration order.
    let mut indices = FxHashMap::default();
    let mut modules = Vec::new();
    for (index, name) in archive.file_names().enumerate() {
        let Ok(name) = name else {
            decoded.complete = false;
            continue;
        };
        let Some((releases, rest)) = name.split_once('/') else {
            continue;
        };
        if !releases.contains(letter) {
            continue;
        }
        let Some((module, file)) = rest.split_once('/') else {
            continue;
        };
        if file == "module-info.sig" {
            let module = SmolStr::new(module);
            indices
                .entry(module.clone())
                .and_modify(|slot| {
                    *slot = None;
                    decoded.complete = false;
                })
                .or_insert_with(|| {
                    modules.push(module);
                    Some(index)
                });
        } else if let Some((package, _)) = file.rsplit_once('/')
            && file.ends_with(".sig")
        {
            packages
                .entry(SmolStr::new(module))
                .or_default()
                .insert(package.replace('/', "."));
        }
    }
    for module in modules {
        let Some(index) = indices.remove(&module).flatten() else {
            continue;
        };
        let descriptor = archive
            .by_index(index)
            .ok()
            .and_then(|entry| {
                crate::jar::read_bounded(entry, crate::jar::MAX_ENTRY_BYTES, "module descriptor")
                    .ok()
            })
            .and_then(|bytes| module_descriptor_from_class_bytes(&bytes));
        decoded.record(&module, descriptor);
    }
    for descriptor in &mut decoded.descriptors {
        if descriptor.packages.is_empty()
            && let Some(found) = packages.remove(descriptor.name.as_str())
        {
            descriptor.packages = found.into_iter().map(SmolStr::new).collect();
        }
    }
    decoded
}
