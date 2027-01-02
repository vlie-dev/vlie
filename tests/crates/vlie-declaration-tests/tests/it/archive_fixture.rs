// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Small archive and module-descriptor fixtures shared by declaration tests.

use std::io::Write as _;
use std::path::Path;
use vlie_salsa::JarEntry;

/// Writes an archive of `entries` into `dir`.
pub(crate) fn jar(dir: &Path, name: &str, entries: &[(&str, Vec<u8>)]) -> JarEntry {
    let path = dir.join(name);
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).expect("a new archive"));
    for (entry, bytes) in entries {
        zip.start_file(*entry, zip::write::SimpleFileOptions::default())
            .expect("a new entry");
        zip.write_all(bytes).expect("an entry's bytes");
    }
    zip.finish().expect("a finished archive");
    let hash = vlie_runtime::hash_archive(&path).expect("a readable archive");
    JarEntry::new(path, *hash.as_bytes())
}

/// The constant pool of a class file.
#[derive(Default)]
struct Constants {
    count: u16,
    bytes: Vec<u8>,
}

impl Constants {
    fn add(&mut self, tag: u8, payload: &[u8]) -> [u8; 2] {
        self.count += 1;
        self.bytes.push(tag);
        self.bytes.extend(payload);
        self.count.to_be_bytes()
    }

    fn text(&mut self, text: &str) -> [u8; 2] {
        let mut payload = (text.len() as u16).to_be_bytes().to_vec();
        payload.extend(text.as_bytes());
        self.add(1, &payload)
    }

    /// A class (7), module (19) or package (20) by its name.
    fn named(&mut self, tag: u8, name: &str) -> [u8; 2] {
        let name = self.text(name);
        self.add(tag, &name)
    }
}

/// A `module-info.class` (JVMS 4.7.25). A required module whose name starts
/// with `+` is required transitively.
pub(crate) fn descriptor(name: &str, requires: &[&str], exports: &[(&str, &[&str])]) -> Vec<u8> {
    const TRANSITIVE: u16 = 0x20;
    let mut constants = Constants::default();
    let this_class = constants.named(7, "module-info");
    let attribute = constants.text("Module");
    let mut module = constants.named(19, name).to_vec();
    module.extend([0; 4]);
    module.extend((requires.len() as u16).to_be_bytes());
    for required in requires {
        let (name, flags) = match required.strip_prefix('+') {
            Some(name) => (name, TRANSITIVE),
            None => (*required, 0),
        };
        module.extend(constants.named(19, name));
        module.extend(flags.to_be_bytes());
        module.extend([0; 2]);
    }
    module.extend((exports.len() as u16).to_be_bytes());
    for (package, targets) in exports {
        module.extend(constants.named(20, &package.replace('.', "/")));
        module.extend([0; 2]);
        module.extend((targets.len() as u16).to_be_bytes());
        for target in *targets {
            module.extend(constants.named(19, target));
        }
    }
    module.extend([0; 6]);
    let mut class = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 53];
    class.extend((constants.count + 1).to_be_bytes());
    class.extend(&constants.bytes);
    class.extend([0x80, 0]);
    class.extend(this_class);
    class.extend([0; 8]);
    class.extend([0, 1]);
    class.extend(attribute);
    class.extend((module.len() as u32).to_be_bytes());
    class.extend(module);
    class
}
