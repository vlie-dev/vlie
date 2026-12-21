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
use std::sync::Arc;

use cafebabe::attributes::AttributeData;
use cafebabe::bytecode::Opcode;
use cafebabe::constant_pool::{LiteralConstant, Loadable};
use parking_lot::Mutex;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_salsa::Db;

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
        .map(|entry| entry.path.as_path())
        .find(|path| path.file_name().is_some_and(|n| n == "modules"))
        .map(read_once)
        .unwrap_or_default()
}

fn read_once(image: &Path) -> Arc<FxHashSet<SmolStr>> {
    type Key = (std::path::PathBuf, u64, Option<std::time::SystemTime>);
    static READ: Mutex<FxHashMap<Key, Arc<FxHashSet<SmolStr>>>> =
        Mutex::new(FxHashMap::with_hasher(FxBuildHasher));
    let Ok(metadata) = std::fs::metadata(image) else {
        return Arc::default();
    };
    let key = (
        image.to_path_buf(),
        metadata.len(),
        metadata.modified().ok(),
    );
    if let Some(found) = READ.lock().get(&key) {
        return found.clone();
    }
    let packages = Arc::new(read_bundle(image));
    READ.lock().insert(key, packages.clone());
    packages
}

fn read_bundle(image: &Path) -> FxHashSet<SmolStr> {
    let Ok(bytes) = crate::jimage::JImage::open(image).and_then(|image| image.read(CT_BUNDLE))
    else {
        return FxHashSet::default();
    };
    proprietary_packages(&bytes)
}

/// The packages whose value in the bundle class `bytes` names
/// `proprietary`.
fn proprietary_packages(bytes: &[u8]) -> FxHashSet<SmolStr> {
    let mut options = cafebabe::ParseOptions::default();
    options.parse_bytecode(true);
    let Ok(class) = cafebabe::parse_class_with_options(bytes, &options) else {
        return FxHashSet::default();
    };
    let strings: Vec<&str> = class
        .methods
        .iter()
        .filter(|m| m.name == "getContents")
        .flat_map(|m| m.attributes.iter())
        .filter_map(|a| match &a.data {
            AttributeData::Code(code) => code.bytecode.as_ref(),
            _ => None,
        })
        .flat_map(|bytecode| bytecode.opcodes.iter())
        .filter_map(|(_, op)| match op {
            Opcode::Ldc(Loadable::LiteralConstant(LiteralConstant::String(s)))
            | Opcode::LdcW(Loadable::LiteralConstant(LiteralConstant::String(s))) => {
                Some(s.as_ref())
            }
            _ => None,
        })
        .collect();
    strings
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|[_, value]| value.split_whitespace().any(|attr| attr == "proprietary"))
        .filter_map(|[key, _]| key.strip_suffix(".*"))
        .map(SmolStr::new)
        .collect()
}
