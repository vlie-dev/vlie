// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, ErrorKind};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;

use interprocess::os::windows::named_pipe::{
    PipeListenerOptions, pipe_mode::Bytes, tokio::PipeListener,
};
use interprocess::os::windows::security_descriptor::SecurityDescriptor;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use widestring::{U16CStr, U16CString};
use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::Storage::FileSystem::{SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{CONNECT_RETRY_DELAY, LocalAddress, LocalListener};
use crate::{EndpointState, Error};

pub(crate) trait PipeIo: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> PipeIo for T {}
pub(crate) type Stream = Box<dyn PipeIo>;

#[derive(Debug)]
pub(crate) struct Address {
    path: String,
    sid: String,
}

impl LocalAddress for Address {
    fn new(build: &str) -> io::Result<Self> {
        // SAFETY: GetCurrentProcess has no arguments and returns a borrowed pseudo-handle.
        let sid = process_sid(unsafe { GetCurrentProcess() })?;
        let path = format!(r"\\.\pipe\vlied-{sid}-{build}");
        Ok(Self { path, sid })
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

fn pipe_busy(error: &io::Error) -> bool {
    error
        .raw_os_error()
        .and_then(|code| u32::try_from(code).ok())
        == Some(ERROR_PIPE_BUSY)
}

fn user_descriptor(sid: &str) -> io::Result<SecurityDescriptor> {
    let descriptor =
        U16CString::from_str(format!("D:P(A;;GA;;;{sid})")).map_err(io::Error::other)?;
    SecurityDescriptor::deserialize(&descriptor)
}

pub(crate) struct Listener {
    pipe: PipeListener<Bytes, Bytes>,
    sid: String,
}

impl LocalListener for Listener {
    async fn accept(&self) -> Result<Stream, Error> {
        let pipe = self.pipe.accept().await?;
        pipe.client_process_id()
            .and_then(|pid| verify_peer(pid, &self.sid))
            .map_err(Error::Peer)?;
        Ok(Box::new(pipe))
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
    let mut sid = null_mut();
    // SAFETY: user holds a valid SID for the lifetime of info and sid is an out pointer.
    if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut sid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: ConvertSidToStringSidW returned a NUL-terminated string allocated by LocalAlloc.
    let text = unsafe { U16CStr::from_ptr_str(sid) }
        .to_string()
        .map_err(io::Error::other);
    // SAFETY: The Rust string conversion is complete and the Win32 string is still owned here.
    unsafe { LocalFree(sid.cast()) };
    text
}

#[cfg(test)]
mod tests {
    use interprocess::os::windows::security_descriptor::AsSecurityDescriptorExt;
    use windows_sys::Win32::Security::DACL_SECURITY_INFORMATION;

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
}
