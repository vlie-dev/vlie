// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the tests ask the system about other processes, and do to them.

#[cfg(windows)]
pub(crate) use platform::late_tool;
#[cfg(unix)]
pub(crate) use platform::terminate;
pub(crate) use platform::{children, interrupt, interruptible, is_running, kill, left_by};

/// Every process below `parent`, at any depth.
pub(crate) fn descendants(parent: u32) -> Vec<u32> {
    let mut found = children(parent);
    let mut next = 0;
    while let Some(&process) = found.get(next) {
        found.extend(children(process));
        next += 1;
    }
    found
}

#[cfg(unix)]
mod platform {
    use std::path::Path;
    use std::process::{Child, Command};

    /// Makes `command` one that [`interrupt`] can reach.
    pub(crate) fn interruptible(command: &mut Command) -> &mut Command {
        command
    }

    /// Interrupts `process`, as a terminal does on Ctrl+C.
    pub(crate) fn interrupt(process: u32) {
        signal(process, libc::SIGINT);
    }

    /// Asks `process` to terminate cleanly (`SIGTERM`).
    pub(crate) fn terminate(process: u32) {
        signal(process, libc::SIGTERM);
    }

    /// Ends `process` at once, so it cleans nothing up.
    pub(crate) fn kill(process: u32) {
        signal(process, libc::SIGKILL);
    }

    fn signal(process: u32, signal: i32) {
        // SAFETY: `kill` takes no pointer; a process that is gone only fails
        // it.
        unsafe { libc::kill(process.cast_signed(), signal) };
    }

    pub(crate) fn is_running(process: u32) -> bool {
        // SAFETY: signal 0 sends nothing and only asks whether the process is
        // there.
        let there = unsafe { libc::kill(process.cast_signed(), 0) } == 0;
        // One that waits for its parent to collect it no longer runs.
        there && !ps(&["-o", "stat=", "-p", &process.to_string()]).starts_with('Z')
    }

    fn ps(args: &[&str]) -> String {
        let output = Command::new("ps").args(args).output().expect("ps runs");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    /// The running processes whose parent is `parent`.
    pub(crate) fn children(parent: u32) -> Vec<u32> {
        ps(&["-A", "-o", "pid=,ppid=,stat="])
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let (child, of) = (fields.next()?.parse().ok()?, fields.next()?.parse::<u32>());
                (of.ok()? == parent && !fields.next()?.starts_with('Z')).then_some(child)
            })
            .collect()
    }

    /// The running processes that `parent`, which has ended, left behind and
    /// whose command line names `path`. The system gave them another parent.
    pub(crate) fn left_by(_parent: &Child, path: &Path) -> Vec<u32> {
        let path = path.to_str().expect("a test path is Unicode");
        ps(&["-A", "-ww", "-o", "pid=,stat=,args="])
            .lines()
            .filter(|line| line.contains(path))
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let process = fields.next()?.parse().ok()?;
                (!fields.next()?.starts_with('Z')).then_some(process)
            })
            .collect()
    }
}

#[cfg(windows)]
mod platform {
    use std::os::windows::io::AsRawHandle as _;
    use std::os::windows::process::CommandExt as _;
    use std::path::Path;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows_sys::Win32::Foundation::{
        CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::System::Console::{
        AttachConsole, CTRL_C_EVENT, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NEW_CONSOLE, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
    };

    /// Tells [`press_ctrl_c`] whose console to press it on.
    const TARGET_VAR: &str = "VLIE_TEST_INTERRUPT";

    /// Makes `command` one that [`interrupt`] can reach: Ctrl+C goes to a whole
    /// console, so it gets one of its own.
    pub(crate) fn interruptible(command: &mut Command) -> &mut Command {
        // SAFETY: a null handler with `FALSE` restores Ctrl+C processing, which
        // the child inherits.
        unsafe { SetConsoleCtrlHandler(None, 0) };
        command.creation_flags(CREATE_NEW_CONSOLE)
    }

    /// Presses Ctrl+C on the console of `process`. Another process does it,
    /// because joining that console means leaving one's own, which the tests on
    /// other threads and their children use.
    pub(crate) fn interrupt(process: u32) {
        let mut sender = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "daemon::process::platform::press_ctrl_c"])
            .env(TARGET_VAR, process.to_string())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let status = loop {
            if let Some(status) = sender.try_wait().unwrap() {
                break status;
            }
            if std::time::Instant::now() >= deadline {
                let _ = sender.kill();
                kill(process);
                panic!("Ctrl+C delivery to process {process} timed out");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert!(status.success(), "Ctrl+C was pressed: {status}");
    }

    unsafe extern "system" fn ignore_interrupt(_event: u32) -> i32 {
        1
    }

    /// The process [`interrupt`] starts. It does nothing in a run of the tests.
    #[test]
    fn press_ctrl_c() {
        let Ok(process) = std::env::var(TARGET_VAR) else {
            return;
        };
        // SAFETY: none of these calls takes a pointer but the handler, a
        // function that returns at once; it keeps this process alive through
        // the event it sends.
        unsafe {
            FreeConsole();
            assert_ne!(AttachConsole(process.parse().unwrap()), 0);
            assert_ne!(SetConsoleCtrlHandler(Some(ignore_interrupt), 1), 0);
            assert_ne!(GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0), 0);
        }
        // The console delivers the event to its processes one by one, this one
        // included.
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    /// Set for the tool of [`late_tool`].
    const LATE_VAR: &str = "VLIE_TEST_LATE_TOOL";

    /// Batch lines that run a tool which writes `started`. At the first Ctrl+C
    /// it starts another one, writes its process ID and a dot to `late`, and
    /// waits for it. The next Ctrl+C ends both.
    pub(crate) fn late_tool() -> String {
        let tests = std::env::current_exe().unwrap();
        format!(
            "set {LATE_VAR}=1\n\"{}\" --exact daemon::process::platform::start_late_tool",
            tests.display()
        )
    }

    static PRESSED: AtomicBool = AtomicBool::new(false);

    unsafe extern "system" fn ignore_first_interrupt(_event: u32) -> i32 {
        i32::from(!PRESSED.swap(true, Ordering::SeqCst))
    }

    /// The tool of [`late_tool`]. It does nothing in a run of the tests.
    #[test]
    fn start_late_tool() {
        if std::env::var_os(LATE_VAR).is_none() {
            return;
        }
        // SAFETY: the handler is a function that touches only a static.
        assert_ne!(
            unsafe { SetConsoleCtrlHandler(Some(ignore_first_interrupt), 1) },
            0
        );
        std::fs::write("started", "").unwrap();
        while !PRESSED.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut late = Command::new("ping")
            .args(["-n", "600", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        std::fs::write("late", format!("{}.", late.id())).unwrap();
        late.wait().unwrap();
    }

    /// A handle that closes itself.
    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: the handle was opened for this value and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn open(process: u32, access: u32) -> Option<Handle> {
        // SAFETY: the call takes no pointer.
        let handle = unsafe { OpenProcess(access, 0, process) };
        (!handle.is_null()).then_some(Handle(handle))
    }

    /// Ends `process` at once, so it cleans nothing up.
    pub(crate) fn kill(process: u32) {
        if let Some(process) = open(process, PROCESS_TERMINATE) {
            // SAFETY: the handle is open and allows this.
            unsafe { TerminateProcess(process.0, 1) };
        }
    }

    fn running(process: &Handle) -> bool {
        // SAFETY: the handle is open with PROCESS_SYNCHRONIZE.
        unsafe { WaitForSingleObject(process.0, 0) == WAIT_TIMEOUT }
    }

    pub(crate) fn is_running(process: u32) -> bool {
        open(process, PROCESS_SYNCHRONIZE).is_some_and(|process| running(&process))
    }

    /// Process creation time as a Windows FILETIME, in 100 ns units.
    fn creation_time(process: HANDLE) -> Option<u64> {
        let mut creation = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        // SAFETY: callers hold an open process handle with query access and
        // all four outputs point to writable values of the required size.
        let queried =
            unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) };
        (queried != 0).then_some(
            (u64::from(creation.dwHighDateTime) << 32) | u64::from(creation.dwLowDateTime),
        )
    }

    /// The running processes whose parent is `parent`. The console host that
    /// Windows starts for a process with a console isn't one it runs.
    pub(crate) fn children(parent: u32) -> Vec<u32> {
        let Some(process) = open(parent, PROCESS_QUERY_LIMITED_INFORMATION) else {
            return Vec::new();
        };
        let created = creation_time(process.0).expect("read parent process creation time");
        children_of(parent, created)
    }

    /// Match both parent PID and lifetime: Windows retains a terminated
    /// parent's PID in its children even after that PID has been reused.
    fn children_of(parent: u32, created: u64) -> Vec<u32> {
        // SAFETY: the call takes no pointer.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        assert_ne!(snapshot, INVALID_HANDLE_VALUE);
        let snapshot = Handle(snapshot);
        // SAFETY: the structure is plain data, for which zeros are valid.
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut found = Vec::new();
        // SAFETY: the snapshot is open and `entry` states its own size.
        let mut more = unsafe { Process32FirstW(snapshot.0, &mut entry) };
        while more != 0 {
            let name = String::from_utf16_lossy(&entry.szExeFile);
            if entry.th32ParentProcessID == parent
                && name.trim_end_matches('\0') != "conhost.exe"
                && open(
                    entry.th32ProcessID,
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                )
                .is_some_and(|child| {
                    running(&child) && creation_time(child.0).is_some_and(|birth| birth >= created)
                })
            {
                found.push(entry.th32ProcessID);
            }
            // SAFETY: as above.
            more = unsafe { Process32NextW(snapshot.0, &mut entry) };
        }
        found
    }

    /// The running processes that `parent`, which has ended, left behind. They
    /// still name it as their parent.
    pub(crate) fn left_by(parent: &Child, _path: &Path) -> Vec<u32> {
        // The child's retained handle still names the original parent after
        // it exits, so query that process object instead of reopening its PID.
        let created =
            creation_time(parent.as_raw_handle()).expect("read exited parent creation time");
        children_of(parent.id(), created)
    }

    #[test]
    fn child_enumeration_checks_the_parent_lifetime() {
        let mut child = Command::new("ping")
            .args(["-n", "600", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let parent = std::process::id();
        let id = child.id();
        let real_children = children(parent);
        let created = creation_time(child.as_raw_handle()).unwrap();
        // Simulate that the recorded parent PID now names a later process,
        // as can happen with a daemon and the orphaned relay of an old starter.
        let reused_parent_children = children_of(parent, created + 1);
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(real_children.contains(&id), "{real_children:?}");
        assert!(
            !reused_parent_children.contains(&id),
            "{reused_parent_children:?}"
        );
    }
}
