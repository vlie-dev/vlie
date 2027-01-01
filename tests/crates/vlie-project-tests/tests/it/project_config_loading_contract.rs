// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

/// Every place a configuration can come from is named, the missing ones
/// too, and none once the directory has a configuration of its own.
#[test]
fn inherited_configuration_places_end_at_the_directorys_own() {
    let base = tempfile::tempdir().unwrap();
    let root = base.path().join("group/app");
    std::fs::create_dir_all(&root).unwrap();
    let user = base.path().join("home/config.toml");
    let places =
        || vlie_project_model::config::inherited_config_files_with_user(&root, Some(user.clone()));
    let expected: Vec<_> = root
        .ancestors()
        .skip(1)
        .map(|above| above.join(vlie_project_model::config::CONFIG_FILE_NAME))
        .chain([user.clone()])
        .collect();
    assert_eq!(places(), expected);
    // Which of them is there makes no difference.
    std::fs::write(
        base.path()
            .join(vlie_project_model::config::CONFIG_FILE_NAME),
        "",
    )
    .unwrap();
    assert_eq!(places(), expected);
    std::fs::write(root.join(vlie_project_model::config::CONFIG_FILE_NAME), "").unwrap();
    assert!(places().is_empty());
}

use std::fs;

use std::path::Path;
use vlie_core::JavaVersion;
use vlie_project_model::config::*;

#[test]
fn user_configuration_keys_match_project_schema() {
    use serde::de::{Error as _, Visitor, value::Error};

    struct Fields<'a>(&'a mut Vec<&'static str>);
    impl<'de> serde::Deserializer<'de> for Fields<'_> {
        type Error = Error;

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Error> {
            Err(Error::custom("expected a struct"))
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Error> {
            self.0.extend_from_slice(fields);
            Err(Error::custom("captured schema fields"))
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 u8 u16 u32 u64 f32 f64 char str string
            bytes byte_buf option unit unit_struct newtype_struct seq tuple
            tuple_struct map enum identifier ignored_any
        }
    }

    let mut keys = Vec::new();
    let _ = deserialize_schema_probe(Fields(&mut keys));
    let _ = deserialize_raw_config(Fields(&mut keys));
    keys.retain(|key| *key != "daemon");
    keys.sort_unstable();
    let mut expected = vlie_config::PROJECT_CONFIG_KEYS.to_vec();
    expected.sort_unstable();
    assert_eq!(keys, expected);
}

#[test]
fn find_config_file_uses_user_file_after_ancestor_search() {
    let tmp = tempfile::TempDir::new().unwrap();
    let user = tmp.path().join("config.toml");
    fs::write(&user, "[project]\njava_version = 21").unwrap();
    // Keep the user path to check that an ancestor file supersedes it.
    assert_eq!(
        find_config_file_with_user(tmp.path(), Some(user.clone())),
        Some(user.clone())
    );
    let project = tmp.path().join(CONFIG_FILE_NAME);
    fs::write(&project, "").unwrap();
    assert_eq!(
        find_config_file_with_user(tmp.path(), Some(user)),
        Some(project)
    );
}

#[test]
fn parse_strips_utf8_bom_and_compares_user_config_canonically() {
    let parsed = parse(
        "\u{feff}[project]\njava_version = 17\n",
        Path::new(".vlie.toml"),
    )
    .unwrap();
    assert_eq!(parsed.project.java_version, Some(JavaVersion(17)));

    let tmp = tempfile::TempDir::new().unwrap();
    let file = tmp.path().join("config.toml");
    fs::write(&file, "").unwrap();
    let dotdot = tmp.path().join("sub/../config.toml");
    fs::create_dir(tmp.path().join("sub")).unwrap();
    assert!(paths_refer_to_same_file(&file, &dotdot));
    #[cfg(unix)]
    {
        let link = tmp.path().join("config-link.toml");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(paths_refer_to_same_file(&file, &link));
    }
}
