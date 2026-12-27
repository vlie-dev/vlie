// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Finite command discovery and recovery.

use crate::server::ServerState;

use super::super::SessionError;

#[tokio::test]
async fn command_refresh_recovers_from_unreadable_sources_in_all_folders() {
    use std::os::unix::fs::PermissionsExt;

    for folder_count in [1, 2] {
        let tmp = tempfile::tempdir().unwrap();
        let mut state = ServerState::for_test();
        let base = tmp.path().canonicalize().unwrap();
        for index in 0..folder_count {
            let root = base.join(format!("folder{index}"));
            let dir = root.join("sources");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(format!("A{index}.java")),
                format!("class A{index} {{}}"),
            )
            .unwrap();
            let report = vlie_workspace::bootstrap_workspace(
                &mut state.workspace.db,
                &mut state.workspace.vfs,
                &root,
            );
            state.roots.push(root);
            state.workspace.layout.extend(report.layout);
        }
        assert!(state.prepare_command_refresh().read().discovery.is_none());
        let last_dir = base
            .join(format!("folder{}", folder_count - 1))
            .join("sources");
        let last_file = last_dir.join(format!("A{}.java", folder_count - 1));
        for (locked, background_recovery, changed_stamp) in [
            (last_dir, false, false),
            (last_file.clone(), true, false),
            (last_file, false, true),
        ] {
            if changed_stamp {
                // Force the scanner to request validation, rather than read
                // and report the failure during same-stamp verification.
                let mtime = locked.metadata().unwrap().modified().unwrap();
                std::fs::write(&locked, format!("class A{} {{ int n; }}", folder_count - 1))
                    .unwrap();
                std::fs::File::options()
                    .write(true)
                    .open(&locked)
                    .unwrap()
                    .set_modified(mtime + std::time::Duration::from_secs(2))
                    .unwrap();
            }
            let permissions = locked.metadata().unwrap().permissions();
            let is_dir = locked.is_dir();
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o0)).unwrap();
            let denied = if is_dir {
                std::fs::read_dir(&locked).is_err()
            } else {
                std::fs::read(&locked).is_err()
            };
            let result = state.prepare_command_refresh().read();
            let outcome = state.apply_command_refresh(result);
            std::fs::set_permissions(&locked, permissions).unwrap();
            if !denied {
                continue;
            }
            assert!(
                matches!(outcome, Err(SessionError::Disk { path, .. }) if path.starts_with(&locked))
            );
            assert!(state.workspace.layout.unread_paths().next().is_some());
            if background_recovery {
                crate::disk_sync::reconcile_now(&mut state);
            } else {
                let recovered = state.prepare_command_refresh().read();
                assert!(recovered.discovery.is_some());
                state.apply_command_refresh(recovered).unwrap();
            }
            assert!(state.workspace.layout.unread_paths().next().is_none());
            assert!(state.prepare_command_refresh().read().discovery.is_none());
            assert_eq!(state.workspace.vfs.file_count(), folder_count);
            if changed_stamp {
                let file = state.workspace.vfs.lookup(&locked).unwrap();
                assert!(state.workspace.vfs.content(file).contains("int n;"));
            }
        }
    }
}
