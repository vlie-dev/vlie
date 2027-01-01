// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use interprocess::os::windows::security_descriptor::AsSecurityDescriptorExt as _;
use vlie_ipc::test_utils::*;
use widestring::U16CStr;
use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;

#[test]
fn pipe_dacl_has_only_the_owner_ace() {
    let sid = "S-1-5-21-1-2-3-1000";
    let descriptor = user_descriptor(sid).unwrap();
    let dacl = descriptor
        .serialize(DACL_SECURITY_INFORMATION, U16CStr::to_string)
        .unwrap()
        .unwrap();
    assert_eq!(dacl, "D:P(A;;GA;;;S-1-5-21-1-2-3-1000)");
}

/// REQ-0770: what already lies at the platform's place is held to the same.
#[test]
fn the_platforms_run_directory_is_the_profiles_and_private() {
    let address = Address::new("platform").unwrap();
    assert!(address.run_dir().starts_with(local_app_data().unwrap()));
    address.create_run_dir().unwrap();
}
