// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_core::ContentHash;
use vlie_vfs::SourceEncoding;
use vlie_workspace_writes::write::{Manifest, ManifestEntry};

fn manifest(encoding: &str) -> Manifest {
    let original = ContentHash::of("old");
    let written = ContentHash::of("new");
    Manifest {
        run_id: "run".to_owned(),
        entries: vec![
            ManifestEntry::Replace {
                path: "A.java".into(),
                backup: "0".into(),
                original_hash: original,
                written_hash: written,
                temp_path: ".A.java.vlie-tmp".into(),
                encoding: encoding.into(),
            },
            ManifestEntry::Create {
                path: "B.kt".into(),
                written_hash: written,
                encoding: encoding.into(),
            },
            ManifestEntry::Move {
                from: "C.java".into(),
                to: "D.java".into(),
                backup: "1".into(),
                original_hash: original,
                written_hash: written,
                encoding: encoding.into(),
            },
            ManifestEntry::Delete {
                path: "E.kt".into(),
                backup: "2".into(),
                original_hash: original,
                encoding: encoding.into(),
            },
        ],
    }
}

#[test]
fn manifest_legacy_entries_default_to_utf8() {
    let expected = manifest(SourceEncoding::utf8().name());
    let mut serialized = serde_json::to_value(&expected).unwrap();
    for entry in serialized["entries"].as_array_mut().unwrap() {
        assert!(entry.as_object_mut().unwrap().remove("encoding").is_some());
    }
    assert_eq!(
        serde_json::from_value::<Manifest>(serialized).unwrap(),
        expected
    );
}

#[test]
fn manifest_retains_explicit_encoding_for_every_operation() {
    let expected = manifest("UTF-16LE");
    assert_eq!(
        serde_json::from_str::<Manifest>(&serde_json::to_string(&expected).unwrap()).unwrap(),
        expected
    );
}
