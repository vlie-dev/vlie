// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, ErrorKind};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use interprocess::os::windows::named_pipe::{
    PipeListenerOptions, pipe_mode::Bytes, tokio::PipeListener,
};
use interprocess::os::windows::security_descriptor::{
    AsSecurityDescriptorExt as _, SecurityDescriptor,
};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use widestring::{U16CStr, U16CString};
use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce, GetTokenInformation,
    OWNER_SECURITY_INFORMATION, PSID, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};

use super::{CONNECT_RETRY_DELAY, LocalAddress, LocalListener};
use crate::{EndpointState, Error};

pub(crate) trait PipeIo: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> PipeIo for T {}
pub(crate) type Stream = Box<dyn PipeIo>;

#[derive(Debug)]
pub(crate) struct Address {
    path: String,
    name: String,
    run_dir: PathBuf,
    sid: String,
}

impl LocalAddress for Address {
    type Stream = Stream;

    fn new(name: &str) -> io::Result<Self> {
        let sid = own_sid()?;
        Ok(Self {
            path: format!(r"\\.\pipe\vlied-{sid}-{name}"),
            name: format!("vlied-{name}"),
            run_dir: local_app_data()?.join("vlie").join("run"),
            sid,
        })
    }

    fn in_directory(name: &str, parent: &Path) -> io::Result<Self> {
        let sid = own_sid()?;
        // Pipes share one namespace, so the directory goes into the name.
        let place = parent.canonicalize()?;
        let place = xxhash_rust::xxh3::xxh3_64(place.as_os_str().as_encoded_bytes());
        Ok(Self {
            path: format!(r"\\.\pipe\vlied-{sid}-{name}-{place:016x}"),
            name: format!("vlied-{name}"),
            run_dir: parent.join("vlie"),
            sid,
        })
    }

    fn run_dir(&self) -> &Path {
        &self.run_dir
    }

    fn create_run_dir(&self) -> io::Result<()> {
        if let Some(parent) = self.run_dir.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let path = wide(&self.run_dir)?;
        let descriptor = sddl(&format!("O:{0}D:P(A;OICI;FA;;;{0})", self.sid))?;
        // SAFETY: SECURITY_ATTRIBUTES is a C structure for which all zeros is a valid value.
        let mut attributes: SECURITY_ATTRIBUTES = unsafe { std::mem::zeroed() };
        // The structure's size is a few machine words.
        attributes.nLength = std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32;
        descriptor.write_to_security_attributes(&mut attributes);
        // SAFETY: path is NUL-terminated, and attributes points into descriptor, which outlives
        // the call.
        if unsafe { CreateDirectoryW(path.as_ptr(), &attributes) } == 0 {
            let error = io::Error::last_os_error();
            if error.kind() != ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
        validate_directory(&self.run_dir, &self.sid)
    }

    fn file(&self, extension: &str) -> PathBuf {
        self.run_dir.join(&self.name).with_extension(extension)
    }

    fn bind(&self) -> io::Result<Listener> {
        let options = PipeListenerOptions::new()
            .path(self.path.as_str())
            .accept_remote(false)
            .security_descriptor(Some(user_descriptor(&self.sid)?));
        Ok(Listener {
            pipe: options.create_tokio_duplex()?,
            sid: self.sid.clone(),
        })
    }

    async fn connect(&self) -> Result<Stream, Error> {
        let client = loop {
            match self.open() {
                Err(error) if pipe_busy(&error) => {
                    tokio::time::sleep(CONNECT_RETRY_DELAY).await;
                }
                result => break result?,
            }
        };
        self.verify_server(&client).map_err(Error::Peer)?;
        Ok(Box::new(client))
    }

    async fn probe(&self) -> io::Result<EndpointState> {
        match self.open() {
            Ok(client) => {
                self.verify_server(&client)?;
                Ok(EndpointState::Live)
            }
            Err(error) if pipe_busy(&error) => Ok(EndpointState::Live),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(EndpointState::Absent),
            Err(error) => Err(error),
        }
    }
}

impl Address {
    fn open(&self) -> io::Result<NamedPipeClient> {
        ClientOptions::new()
            .security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION)
            .open(&self.path)
    }

    fn verify_server(&self, client: &NamedPipeClient) -> io::Result<()> {
        let mut pid = 0;
        // SAFETY: The live pipe handle is borrowed and pid points to writable storage.
        if unsafe { GetNamedPipeServerProcessId(client.as_raw_handle(), &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        verify_peer(pid, &self.sid)
    }
}

/// The address of a pipe a user named. It holds no run directory.
fn named(pipe: &str) -> io::Result<Address> {
    Ok(Address {
        path: pipe.to_owned(),
        name: String::new(),
        run_dir: PathBuf::new(),
        sid: own_sid()?,
    })
}

/// Listen on a pipe a user named, for the same user only.
pub(crate) fn listen_at_pipe(pipe: &str) -> io::Result<Listener> {
    named(pipe)?.bind()
}

/// Connect to a pipe a user named, and check that this user serves it.
pub(crate) async fn connect_to_pipe(pipe: &str) -> Result<Stream, Error> {
    named(pipe)?.connect().await
}

pub(crate) async fn listen_at_path(_path: &Path) -> io::Result<Listener> {
    Err(super::foreign("unix://"))
}

pub(crate) async fn connect_to_path(_path: &Path) -> Result<Stream, Error> {
    Err(super::foreign("unix://").into())
}

fn pipe_busy(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .and_then(|code| u32::try_from(code).ok())
        == Some(ERROR_PIPE_BUSY)
}

fn user_descriptor(sid: &str) -> io::Result<SecurityDescriptor> {
    sddl(&format!("D:P(A;;GA;;;{sid})"))
}

/// The security descriptor `text` states in the security descriptor definition language.
fn sddl(text: &str) -> io::Result<SecurityDescriptor> {
    let text = U16CString::from_str(text).map_err(io::Error::other)?;
    SecurityDescriptor::deserialize(&text)
}

fn wide(path: &Path) -> io::Result<U16CString> {
    U16CString::from_os_str(path).map_err(io::Error::other)
}

/// The user's local application data directory, from the profile rather than from
/// `LOCALAPPDATA`, which a caller can set to anything.
fn local_app_data() -> io::Result<PathBuf> {
    let mut text = null_mut();
    // SAFETY: the folder ID is a constant, a null token stands for the current user, and text is an
    // out pointer.
    let status = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut text) };
    let path = if status == 0 {
        // SAFETY: a successful call returned a NUL-terminated string.
        Ok(PathBuf::from(
            unsafe { U16CStr::from_ptr_str(text) }.to_os_string(),
        ))
    } else {
        Err(io::Error::from_raw_os_error(status))
    };
    // SAFETY: the caller frees the string whether or not the call succeeded, and it is used no
    // longer.
    unsafe { CoTaskMemFree(text.cast()) };
    path
}

/// The accounts besides the user that a private directory may admit: the system and its
/// administrators, who can read every file as it is.
const TRUSTED_SIDS: [&str; 2] = ["S-1-5-18", "S-1-5-32-544"];

/// Checks that `directory` is no link, belongs to the user `sid`, and admits nobody but that user
/// and [`TRUSTED_SIDS`].
fn validate_directory(directory: &Path, sid: &str) -> io::Result<()> {
    let refused = |reason: &str| {
        Err(io::Error::new(
            ErrorKind::PermissionDenied,
            format!("the IPC directory {} {reason}", directory.display()),
        ))
    };
    // A junction counts as a link here.
    if !std::fs::symlink_metadata(directory)?.is_dir() {
        return refused("is no directory");
    }
    let path = wide(directory)?;
    let (mut owner, mut dacl, mut descriptor) = (null_mut(), null_mut(), null_mut());
    // SAFETY: path is NUL-terminated and the rest are out pointers or null.
    let status = unsafe {
        GetNamedSecurityInfoW(
            path.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status.cast_signed()));
    }
    // SAFETY: the successful call set owner and dacl to parts of descriptor, which is freed only
    // below.
    let read = unsafe { sid_text(owner).and_then(|owner| Ok((owner, admitted(dacl)?))) };
    // SAFETY: GetNamedSecurityInfoW allocated descriptor for the caller to free, and nothing
    // borrows from it any longer.
    unsafe { LocalFree(descriptor) };
    let (owner, admitted) = read?;
    if owner != sid {
        return refused("belongs to another user");
    }
    match admitted {
        Some(sids)
            if sids
                .iter()
                .all(|s| s == sid || TRUSTED_SIDS.contains(&&**s)) =>
        {
            Ok(())
        }
        _ => refused("is open to other users"),
    }
}

/// The SIDs `dacl` grants any access, or `None` when it admits everybody or grants access in a way
/// this doesn't read.
///
/// # Safety
///
/// `dacl` is null or points to a valid access control list.
unsafe fn admitted(dacl: *const ACL) -> io::Result<Option<Vec<String>>> {
    if dacl.is_null() {
        return Ok(None);
    }
    let mut sids = Vec::new();
    // SAFETY: dacl is not null, so the caller vouches for it.
    let count = unsafe { (*dacl).AceCount };
    for index in 0..u32::from(count) {
        let mut entry = null_mut();
        // SAFETY: dacl is valid, index is below its count, and entry is an out pointer.
        if unsafe { GetAce(dacl, index, &mut entry) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: every entry starts with a header.
        let kind = u32::from(unsafe { (*entry.cast::<ACE_HEADER>()).AceType });
        match kind {
            ACCESS_DENIED_ACE_TYPE => {}
            ACCESS_ALLOWED_ACE_TYPE => {
                let entry = entry.cast::<ACCESS_ALLOWED_ACE>();
                // SAFETY: an entry of this type holds its SID from `SidStart` on.
                sids.push(unsafe { sid_text((&raw mut (*entry).SidStart).cast()) }?);
            }
            _ => return Ok(None),
        }
    }
    Ok(Some(sids))
}

fn own_sid() -> io::Result<String> {
    // SAFETY: GetCurrentProcess has no arguments and returns a borrowed pseudo-handle.
    process_sid(unsafe { GetCurrentProcess() })
}

pub(crate) struct Listener {
    pipe: PipeListener<Bytes, Bytes>,
    sid: String,
}

impl LocalListener for Listener {
    type Stream = Stream;

    async fn accept(&self) -> Result<Stream, Error> {
        let pipe = self.pipe.accept().await?;
        pipe.client_process_id()
            .and_then(|pid| verify_peer(pid, &self.sid))
            .map_err(Error::Peer)?;
        Ok(Box::new(pipe))
    }

    /// Closing the last instance removes the pipe's name.
    fn close(self) -> io::Result<()> {
        Ok(())
    }
}

fn verify_peer(pid: u32, expected: &str) -> io::Result<()> {
    // SAFETY: OpenProcess takes only values and returns a new handle or NULL.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The non-null handle just returned by OpenProcess is owned by this function.
    let process = unsafe { OwnedHandle::from_raw_handle(handle) };
    if process_sid(process.as_raw_handle())? == expected {
        return Ok(());
    }
    Err(io::Error::new(
        ErrorKind::PermissionDenied,
        "IPC peer SID differs",
    ))
}

fn process_sid(process: HANDLE) -> io::Result<String> {
    let mut handle = null_mut();
    // SAFETY: process is borrowed for this call and handle points to writable storage.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut handle) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcessToken succeeded and gave this function ownership of the handle.
    let token = unsafe { OwnedHandle::from_raw_handle(handle) };
    let mut size = 0;
    // SAFETY: A null buffer of size zero requests the necessary storage size.
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size) };
    if (size as usize) < std::mem::size_of::<TOKEN_USER>() {
        return Err(io::Error::last_os_error());
    }
    let mut info = vec![0usize; (size as usize).div_ceil(std::mem::size_of::<usize>())];
    let mut written = 0;
    // SAFETY: info is suitably aligned and contains at least size writable bytes.
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            info.as_mut_ptr().cast(),
            size,
            &mut written,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: GetTokenInformation filled the aligned buffer with TOKEN_USER and its SID.
    let user = unsafe { &*info.as_ptr().cast::<TOKEN_USER>() };
    // SAFETY: user holds a valid SID for the lifetime of info.
    unsafe { sid_text(user.User.Sid) }
}

/// `sid` in its text form.
///
/// # Safety
///
/// `sid` points to a valid SID.
unsafe fn sid_text(sid: PSID) -> io::Result<String> {
    let mut text = null_mut();
    // SAFETY: the caller vouches for sid, and text is an out pointer.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: ConvertSidToStringSidW returned a NUL-terminated string allocated by LocalAlloc.
    let owned = unsafe { U16CStr::from_ptr_str(text) }
        .to_string()
        .map_err(io::Error::other);
    // SAFETY: The Rust string conversion is complete and the Win32 string is still owned here.
    unsafe { LocalFree(text.cast()) };
    owned
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// REQ-0770: the lock and the log lie in a directory no other user can write to, also when it
    /// is made in a place whose permissions it would inherit.
    #[test]
    fn the_run_directory_is_private_and_one_open_to_others_is_refused() {
        let parent = tempfile::tempdir().unwrap();
        let address = Address::in_directory("private", parent.path()).unwrap();
        address.create_run_dir().unwrap();
        // One that is there already passes too.
        address.create_run_dir().unwrap();
        assert!(address.file("lock").starts_with(address.run_dir()));

        // Everyone, by SID, because account names are translated.
        let opened = std::process::Command::new("icacls")
            .arg(address.run_dir())
            .args(["/grant", "*S-1-1-0:(OI)(CI)M"])
            .output()
            .unwrap();
        assert!(opened.status.success(), "{opened:?}");
        let error = address.create_run_dir().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::PermissionDenied);
    }

    /// REQ-0770: what already lies at the platform's place is held to the same.
    #[test]
    fn the_platforms_run_directory_is_the_profiles_and_private() {
        let address = Address::new("platform").unwrap();
        assert!(address.run_dir().starts_with(local_app_data().unwrap()));
        address.create_run_dir().unwrap();
    }
}
