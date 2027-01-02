// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_project_model::Config;
use vlie_salsa::{Db, VlieDatabase};
use vlie_test_mocks::database_with_validation_count;
use vlie_workspace_extensions::{ExtensionTrust, apply_extensions};

#[test]
fn extension_config_files_carries_medium_durability() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use vlie_salsa::Durability;

    #[salsa::tracked(returns(copy))]
    fn read_ext_cfg_inner(db: &dyn Db) -> usize {
        let cfg = db.extension_config_files().unwrap();
        let _ = cfg.root(db);
        let _ = cfg.files(db);
        let _ = cfg.imported(db);
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_ext_cfg(db: &dyn Db) -> usize {
        read_ext_cfg_inner(db)
    }

    #[salsa::tracked(returns(copy))]
    fn read_active_ext_inner(db: &dyn Db) -> usize {
        let _ = db.active_extensions();
        1
    }
    #[salsa::tracked(returns(copy))]
    fn read_active_ext(db: &dyn Db) -> usize {
        read_active_ext_inner(db)
    }

    let tmp = tempfile::tempdir().unwrap();
    let validations = Arc::new(AtomicUsize::new(0));
    let mut db = database_with_validation_count(validations.clone());
    let _ = apply_extensions(
        &mut db,
        &Config::default(),
        tmp.path(),
        ExtensionTrust::Untrusted,
    );

    assert_eq!(read_ext_cfg(&db), 1);
    assert_eq!(read_active_ext(&db), 1);

    salsa::Database::synthetic_write(&mut db, Durability::LOW);
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_ext_cfg(&db), 1);
    assert_eq!(validations.load(Ordering::Relaxed) - before, 1);
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_active_ext(&db), 1);
    assert_eq!(validations.load(Ordering::Relaxed) - before, 1);

    salsa::Database::synthetic_write(&mut db, Durability::MEDIUM);
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_active_ext(&db), 1);
    assert_eq!(
        validations.load(Ordering::Relaxed) - before,
        1,
        "ActiveExtensions must stay HIGH durability across MEDIUM writes"
    );
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_ext_cfg(&db), 1);
    assert_eq!(
        validations.load(Ordering::Relaxed) - before,
        2,
        "ExtensionConfigFiles must be MEDIUM durability and revalidate after a MEDIUM write"
    );

    salsa::Database::synthetic_write(&mut db, Durability::HIGH);
    let before = validations.load(Ordering::Relaxed);
    assert_eq!(read_active_ext(&db), 1);
    assert_eq!(validations.load(Ordering::Relaxed) - before, 2);
}

#[test]
fn reapplying_collected_extensions_updates_existing_configuration_input() {
    use vlie_workspace_extensions::{apply_collected_extensions, collect_extensions};
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let first_root = first.path().canonicalize().unwrap();
    let second_root = second.path().canonicalize().unwrap();
    std::fs::write(first_root.join("lombok.config"), "from = first\n").unwrap();
    std::fs::write(second_root.join("lombok.config"), "import local.config\n").unwrap();
    std::fs::write(second_root.join("local.config"), "from = imported\n").unwrap();
    let mut db = VlieDatabase::new();
    let config = Config::default();
    apply_collected_extensions(
        &mut db,
        &config,
        &first_root,
        collect_extensions(&first_root, ExtensionTrust::Untrusted),
    );
    let input = db.extension_config_files().unwrap();
    assert_eq!(input.root(&db), &vlie_core::logical_path(&first_root));
    assert_eq!(&*input.files(&db)[0].text, "from = first\n");
    assert!(input.imported(&db).is_empty());
    apply_collected_extensions(
        &mut db,
        &config,
        &second_root,
        collect_extensions(&second_root, ExtensionTrust::Untrusted),
    );
    assert!(db.extension_config_files() == Some(input));
    assert_eq!(input.root(&db), &vlie_core::logical_path(&second_root));
    assert_eq!(&*input.files(&db)[0].text, "import local.config\n");
    assert_eq!(&*input.imported(&db)[0].text, "from = imported\n");
    std::fs::remove_file(second_root.join("local.config")).unwrap();
    apply_collected_extensions(
        &mut db,
        &config,
        &second_root,
        collect_extensions(&second_root, ExtensionTrust::Untrusted),
    );
    assert!(db.extension_config_files() == Some(input));
    assert!(input.imported(&db).is_empty());
}
