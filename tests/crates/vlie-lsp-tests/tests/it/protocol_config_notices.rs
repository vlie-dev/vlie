// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use vlie_lsp_editor_state::format_configs::{Notice, NoticeRegistry};

#[test]
fn daemon_notice_registry_rejects_late_observations() {
    let mut warned = NoticeRegistry::default();
    let path = Path::new(".vlie.toml");
    assert!(!warned.observe(
        path,
        Notice {
            order: 2,
            ignored: false
        }
    ));
    assert!(!warned.observe(
        path,
        Notice {
            order: 1,
            ignored: true
        }
    ));
    assert!(!warned.latest(path).unwrap().ignored);
    assert!(warned.observe(
        path,
        Notice {
            order: 3,
            ignored: true
        }
    ));
    assert!(!warned.observe(
        path,
        Notice {
            order: 4,
            ignored: true
        }
    ));
    assert!(!warned.observe(
        path,
        Notice {
            order: 2,
            ignored: false
        }
    ));
    assert!(warned.latest(path).unwrap().ignored);
}

#[test]
fn a_missing_config_check_preserves_a_replacement_notice() {
    let replaced = PathBuf::from("/w/.vlie.toml");
    let gone = PathBuf::from("/w/sub/.vlie.toml");
    let mut warned = NoticeRegistry::default();
    assert!(warned.observe(
        &replaced,
        Notice {
            order: 2,
            ignored: true
        }
    ));
    assert!(warned.observe(
        &gone,
        Notice {
            order: 3,
            ignored: true
        }
    ));
    assert!(!warned.observe(
        &replaced,
        Notice {
            order: 1,
            ignored: false
        }
    ));
    assert!(!warned.observe(
        &gone,
        Notice {
            order: 4,
            ignored: false
        }
    ));
    assert_eq!(warned.latest(&replaced).unwrap().order, 2);
    assert!(warned.latest(&replaced).unwrap().ignored);
    assert!(!warned.latest(&gone).unwrap().ignored);
}
