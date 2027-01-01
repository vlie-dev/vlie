// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The packages the JDK's compiler marks proprietary for a compilation that
//! reads the runtime image without the module system, at a source level
//! below 9 with no `--release`.
//!
//! javac's `ClassFinder.getSupplementaryFlags` reads them from its own
//! `ct.properties`, which the JDK build compiles into the resource bundle
//! class `com.sun.tools.javac.resources.ct` of the `jdk.compiler` module: a
//! `ListResourceBundle` whose `getContents` loads each key, a package's name
//! with `.*`, then its value, such as `proprietary compact1`, as two string
//! constants. The bundle is read from the runtime image the classpath
//! names, so the packages are those of the JDK Vlie reads.

use std::path::Path;
use std::sync::{Arc, LazyLock};

use cafebabe::attributes::AttributeData;
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::Db;

use vlie_class_file::class_parser::{loaded_strings, read_class};
use vlie_runtime::archive_memo::ArchiveMemo;

/// Where the bundle sits in the runtime image.
const CT_BUNDLE: &str = "/jdk.compiler/com/sun/tools/javac/resources/ct.class";

/// The packages the runtime image the classpath names marks proprietary,
/// read once per process per image; empty when the classpath holds no
/// runtime image or the image holds no bundle.
pub fn jdk_proprietary_packages(db: &dyn Db) -> Arc<FxHashSet<SmolStr>> {
    let Some(classpath) = db.classpath() else {
        return Arc::default();
    };
    classpath
        .jars(db)
        .iter()
        .find(|entry| entry.path.file_name().is_some_and(|n| n == "modules"))
        .map(|entry| read_once(&entry.path, entry.hash))
        .unwrap_or_default()
}

fn read_once(image: &Path, hash: [u8; 16]) -> Arc<FxHashSet<SmolStr>> {
    type Key = (
        std::path::PathBuf,
        [u8; 16],
        u64,
        Option<std::time::SystemTime>,
    );
    type Value = (Arc<FxHashSet<SmolStr>>, bool);
    static READ: LazyLock<ArchiveMemo<Key, Value>> = LazyLock::new(|| ArchiveMemo::new(16));
    let Ok(metadata) = std::fs::metadata(image) else {
        return Arc::default();
    };
    let key = (
        image.to_path_buf(),
        hash,
        metadata.len(),
        metadata.modified().ok(),
    );
    READ.get_or_init_if(
        key,
        || {
            let Ok(image) = vlie_binary_archives::jimage::JImage::open_for_hash(image, hash) else {
                return (Arc::default(), false);
            };
            let current = crate::queries::matches_identity(hash, Some(image.identity()));
            match image.read(CT_BUNDLE) {
                Ok(bytes) => match proprietary_packages(&bytes) {
                    Some(packages) => (Arc::new(packages), current),
                    None => (Arc::default(), false),
                },
                Err(vlie_binary_archives::jimage::JImageError::NotFound(_)) => {
                    (Arc::default(), current)
                }
                Err(_) => (Arc::default(), false),
            }
        },
        |(_, current)| *current,
    )
    .0
}

/// The packages whose value in the bundle class `bytes` names
/// `proprietary`.
fn proprietary_packages(bytes: &[u8]) -> Option<FxHashSet<SmolStr>> {
    let class = read_class(bytes).ok()?;
    let mut methods = class.methods.iter().filter(|method| {
        method.name == "getContents" && method.descriptor.to_string() == "()[[Ljava/lang/Object;"
    });
    let method = methods.next()?;
    let mut bodies = method
        .attributes
        .iter()
        .filter_map(|attr| match &attr.data {
            AttributeData::Code(code) => Some(code.code),
            _ => None,
        });
    let code = bodies.next()?;
    if methods.next().is_some() || bodies.next().is_some() {
        return None;
    }
    let strings = loaded_strings(bytes, code)?;
    let (pairs, _) = strings.as_chunks::<2>();
    Some(
        pairs
            .iter()
            .filter(|[_, value]| value.split_whitespace().any(|attr| attr == "proprietary"))
            .filter_map(|[key, _]| key.strip_suffix(".*"))
            .map(SmolStr::new)
            .collect(),
    )
}
