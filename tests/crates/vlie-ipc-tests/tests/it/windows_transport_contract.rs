// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::os::windows::io::AsRawHandle as _;
use std::path::PathBuf;
use std::process::Command;
use std::ptr::null_mut;

use interprocess::os::windows::security_descriptor::{
    AsSecurityDescriptorExt, BorrowedSecurityDescriptor, SecurityDescriptor,
};
use tokio::net::windows::named_pipe::ClientOptions;
use vlie_ipc::{Address, Endpoint, Listener};
use widestring::{U16CStr, U16CString};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;

/// The entries of the access control list of `descriptor` in their text form.
fn entries(descriptor: &impl AsSecurityDescriptorExt) -> String {
    let text = descriptor
        .serialize(DACL_SECURITY_INFORMATION, U16CStr::to_string)
        .unwrap()
        .unwrap();
    let start = text.find('(').expect("an entry");
    text[start..].to_owned()
}

/// What a descriptor that grants the user who runs the test `right` and nobody else anything has
/// for entries. The system writes the SIDs of some accounts as names, here as well.
fn only_the_user(right: &str) -> String {
    let output = Command::new("whoami")
        .args(["/user", "/fo", "csv", "/nh"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let sid = text.trim().rsplit(',').next().unwrap().trim_matches('"');
    assert!(sid.starts_with("S-1-"), "{text}");
    let text = U16CString::from_str(format!("D:P(A;;{right};;;{sid})")).unwrap();
    entries(&SecurityDescriptor::deserialize(&text).unwrap())
}

#[tokio::test]
async fn pipe_dacl_has_only_the_owner_ace() {
    let name = format!(r"\\.\pipe\vlie-ipc-access-{}", std::process::id());
    let _listener = Listener::bind_at(&Address::Pipe(name.clone()), None)
        .await
        .unwrap();
    let client = ClientOptions::new().open(&name).unwrap();
    let mut descriptor = null_mut();
    // SAFETY: the handle is open while it is borrowed, and the rest are null or an out pointer.
    let status = unsafe {
        GetSecurityInfo(
            client.as_raw_handle(),
            SE_KERNEL_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    assert_eq!(status, 0);
    // SAFETY: the successful call set descriptor to a valid one, which is freed only below.
    let found = entries(&unsafe { BorrowedSecurityDescriptor::from_ptr(descriptor) });
    // SAFETY: the caller frees the descriptor, and nothing borrows from it any longer.
    unsafe { LocalFree(descriptor) };
    // The object may keep the generic right or hold what it stands for.
    let expected = [only_the_user("GA"), only_the_user("FA")];
    assert!(expected.contains(&found), "{found}, not {expected:?}");
}

/// REQ-0770: what already lies at the platform's place is held to the same.
#[test]
fn the_platforms_run_directory_is_the_profiles_and_private() {
    let endpoint = Endpoint::for_build("platform").unwrap();
    let data = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap());
    assert_eq!(endpoint.run_dir(), data.join("vlie").join("run"));
    endpoint.create_run_dir().unwrap();
}
