// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;

use vlie_project_model::Config;
use vlie_salsa::{Db, VlieDatabase};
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
    let mut db = VlieDatabase::with_validation_count(validations.clone());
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
