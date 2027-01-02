// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use vlie_test_mocks::xtask_effects::MemoryFileSystem;
use vlie_xtask_core::filesystem::{ReadFileSystem, effects::FileSystem};
use vlie_xtask_release::release::{
    bundle::{BundlePlan, bundle},
    checksums::{self, SUMS},
    platforms::{AssetKind, PLATFORMS},
};

fn plan() -> BundlePlan<'static> {
    BundlePlan {
        root: Path::new("/repo"),
        directory: Path::new("/bundle"),
        version: "1.2.3",
        build_id: "release",
        commit: "commit",
    }
}
fn digest(files: &dyn FileSystem, path: &Path) -> anyhow::Result<String> {
    checksums::sha256_reader(files.read_bytes(path)?.as_slice())
}
fn fixture() -> MemoryFileSystem {
    let mut files = MemoryFileSystem::default();
    let directory = Path::new("/bundle");
    for kind in [
        AssetKind::Archives,
        AssetKind::Packages,
        AssetKind::Inventories,
        AssetKind::Signing,
    ] {
        for name in kind.names("1.2.3") {
            files.put_file(directory.join(name), "asset");
        }
    }
    for name in ["install.sh", "install.ps1"] {
        files.put_file(Path::new("/repo").join(name), name);
    }
    let text: String = AssetKind::Archives
        .names("1.2.3")
        .iter()
        .map(|name| {
            checksums::record_for(name, &digest(&files, &directory.join(name)).unwrap()).unwrap()
        })
        .collect();
    files.put_file(directory.join(SUMS), text.trim_end());
    files
}

#[test]
fn bundle_assembly_verifies_archives_and_adds_every_package_and_signing_record() {
    let mut files = fixture();
    bundle(&mut files, &plan(), digest).unwrap();
    let text = files.read_text(Path::new("/bundle/SHA256SUMS")).unwrap();
    let sums = checksums::verify(&text, |name| {
        digest(&files, &Path::new("/bundle").join(name))
    })
    .unwrap();
    assert_eq!(sums.len(), 20);
    let info: serde_json::Value = serde_json::from_str(
        &files
            .read_text(Path::new("/bundle/build-info.json"))
            .unwrap(),
    )
    .unwrap();
    assert_eq!(info["version"], "1.2.3");
    assert_eq!(info["build_id"], "release");
    for platform in &PLATFORMS {
        assert_eq!(info["signing"][platform.name], "asset");
        assert!(
            files
                .file_len(&Path::new("/bundle").join(platform.signing()))
                .is_none()
        );
    }
    assert_eq!(
        files.read_text(Path::new("/bundle/install.sh")).unwrap(),
        "install.sh"
    );
}

#[test]
fn a_bundle_validates_every_input_before_writing_any_output() {
    for problem in [
        "archive",
        "checksum",
        "package",
        "inventory",
        "signing",
        "installer",
        "symlink",
    ] {
        let mut files = fixture();
        let directory = Path::new("/bundle");
        let archive = directory.join(&AssetKind::Archives.names("1.2.3")[0]);
        match problem {
            "archive" => files.remove_file(&archive).unwrap(),
            "checksum" => files.put_file(&archive, "changed"),
            "package" => files
                .remove_file(&directory.join(&AssetKind::Packages.names("1.2.3")[0]))
                .unwrap(),
            "inventory" => files
                .remove_file(&directory.join(&AssetKind::Inventories.names("1.2.3")[0]))
                .unwrap(),
            "signing" => {
                files.put_file(directory.join(&AssetKind::Signing.names("1.2.3")[0]), "\n");
            }
            "installer" => files.remove_file(Path::new("/repo/install.sh")).unwrap(),
            "symlink" => files.put_symlink(directory.join("install.sh"), "/elsewhere"),
            _ => unreachable!(),
        }
        let before = files.read_text(&directory.join(SUMS)).unwrap();
        assert!(bundle(&mut files, &plan(), digest).is_err(), "{problem}");
        assert_eq!(files.read_text(&directory.join(SUMS)).unwrap(), before);
        assert!(files.file_len(&directory.join("build-info.json")).is_none());
    }
}
