// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The content hash of one build input, streamed in bounded memory, and how
//! it differs from an earlier one (REQ-1132).

use std::io::{self, Read};
use std::path::Path;

use xxhash_rust::xxh3::Xxh3;

use crate::regular_file::{self, Opened};

/// How much of a build input is held in memory at a time.
const HASH_BUFFER_BYTES: usize = 8_192;

/// A build input as one read finds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildInput {
    /// A regular file, with the 64-bit xxHash3 of its raw bytes as 16 hex
    /// digits.
    Regular(String),
    /// No file is there.
    Missing,
    /// A directory, FIFO, socket or device is there. It is not read.
    NotRegular,
    /// Something is there that can't be opened or read to its end.
    Unreadable,
}

/// How a build input differs from the digest recorded for it.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum InputChange {
    /// The file has the recorded content, or is missing as before.
    Unchanged,
    /// A file is there and none was recorded.
    Created,
    /// The file has other content than recorded.
    Changed,
    /// The recorded file is gone.
    Deleted,
    /// The path can't be read, so its content is unknown.
    Unreadable,
    /// The path names something other than a regular file.
    NotRegular,
}

impl BuildInput {
    /// Compare with `recorded`, the digest of an earlier
    /// [`Regular`](Self::Regular) read, `None` where there was none.
    #[must_use]
    pub fn change_since(&self, recorded: Option<&str>) -> InputChange {
        match (self, recorded) {
            (Self::Regular(_), None) => InputChange::Created,
            (Self::Regular(digest), Some(recorded)) if digest == recorded => InputChange::Unchanged,
            (Self::Regular(_), Some(_)) => InputChange::Changed,
            (Self::Missing, None) => InputChange::Unchanged,
            (Self::Missing, Some(_)) => InputChange::Deleted,
            (Self::NotRegular, _) => InputChange::NotRegular,
            (Self::Unreadable, _) => InputChange::Unreadable,
        }
    }
}

/// Read the build input at `path`, following links. It never waits on a
/// special file.
#[must_use]
pub fn hash_build_input(path: &Path) -> BuildInput {
    let read = regular_file::open(path).and_then(|opened| match opened {
        Opened::Regular(file) => digest(file).map(BuildInput::Regular),
        Opened::Special => Ok(BuildInput::NotRegular),
    });
    read.unwrap_or_else(|error| match error.kind() {
        // A file in the place of a parent directory leaves no file here.
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => BuildInput::Missing,
        _ => BuildInput::Unreadable,
    })
}

fn digest(mut reader: impl Read) -> io::Result<String> {
    let mut buffer = [0u8; HASH_BUFFER_BYTES];
    let mut hasher = Xxh3::new();
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(format!("{:016x}", hasher.digest()))
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::collections::BTreeMap;
    use std::fs;

    use super::*;
    #[cfg(unix)]
    use crate::sync::{
        Freshness, ProjectConfig, check_model, collect_build_file_hashes, model_freshness,
        referenced_build_inputs,
    };

    /// The digest of `input`, which is a regular file.
    fn digest_of(input: &BuildInput) -> &str {
        match input {
            BuildInput::Regular(digest) => digest,
            other => panic!("not a regular file: {other:?}"),
        }
    }

    #[test]
    fn a_build_input_is_told_apart_from_its_recorded_digest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("build.gradle.kts");
        let missing = hash_build_input(&path);
        assert_eq!(missing, BuildInput::Missing);
        assert_eq!(missing.change_since(None), InputChange::Unchanged);

        fs::write(&path, "plugins {}").unwrap();
        let created = hash_build_input(&path);
        assert_eq!(created.change_since(None), InputChange::Created);
        let recorded = digest_of(&created);
        assert_eq!(created.change_since(Some(recorded)), InputChange::Unchanged);

        // Raw bytes count, so a file that isn't UTF-8 isn't an empty one.
        fs::write(&path, [0xff, 0xfe, 0x00]).unwrap();
        let edited = hash_build_input(&path);
        assert_eq!(edited.change_since(Some(recorded)), InputChange::Changed);

        fs::remove_file(&path).unwrap();
        let deleted = hash_build_input(&path);
        assert_eq!(deleted.change_since(Some(recorded)), InputChange::Deleted);

        fs::write(&path, "plugins {}").unwrap();
        let recreated = hash_build_input(&path);
        assert_eq!(recreated.change_since(None), InputChange::Created);
        assert_eq!(
            recreated.change_since(Some(recorded)),
            InputChange::Unchanged
        );

        // A file where a parent directory would be leaves nothing to read.
        assert_eq!(hash_build_input(&path.join("child")), BuildInput::Missing);
        // A directory is never read as a source.
        let directory = hash_build_input(dir.path());
        assert_eq!(
            directory.change_since(Some(recorded)),
            InputChange::NotRegular
        );
    }

    /// A link that leads to itself can't be opened by any user.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_build_input_is_not_a_deleted_one() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pom.xml");
        std::os::unix::fs::symlink(&path, &path).unwrap();
        let input = hash_build_input(&path);
        assert_eq!(input, BuildInput::Unreadable);
        assert_eq!(input.change_since(Some("0")), InputChange::Unreadable);
        assert_eq!(input.change_since(None), InputChange::Unreadable);
    }

    #[cfg(unix)]
    #[test]
    fn a_fifo_or_socket_is_refused_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let fifo = dir.path().join("build.gradle");
        make_fifo(&fifo);
        let socket = dir.path().join("pom.xml");
        let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        for path in [fifo, socket] {
            assert_eq!(hash_build_input(&path), BuildInput::NotRegular, "{path:?}");
            assert!(regular_file::read(&path).is_err(), "{path:?}");
        }
    }

    #[cfg(unix)]
    fn make_fifo(path: &Path) {
        let made = std::process::Command::new("mkfifo")
            .arg(path)
            .status()
            .unwrap();
        assert!(made.success());
    }

    /// A model that recorded a build file, and a script it applies, finds both
    /// stale once a FIFO takes their place, and reads neither.
    #[cfg(unix)]
    #[test]
    fn freshness_finds_a_fifo_in_place_of_a_build_file_stale() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("build.gradle"), "apply from: 'extra.txt'").unwrap();
        fs::write(root.join("extra.txt"), "// applied").unwrap();
        let model = model_with(&collect_build_file_hashes(root, None));
        assert_eq!(model_freshness(root, &model), Freshness::Current);

        fs::remove_file(root.join("extra.txt")).unwrap();
        make_fifo(&root.join("extra.txt"));
        assert_eq!(
            model_freshness(root, &model),
            Freshness::Stale {
                changed: vec![root.join("extra.txt")]
            }
        );

        fs::remove_file(root.join("build.gradle")).unwrap();
        make_fifo(&root.join("build.gradle"));
        let Freshness::Stale { changed } = model_freshness(root, &model) else {
            panic!("a FIFO is not the recorded build file");
        };
        assert_eq!(changed, [root.join("build.gradle"), root.join("extra.txt")]);
    }

    #[cfg(unix)]
    fn model_with(build_files: &BTreeMap<String, String>) -> ProjectConfig {
        serde_json::from_value(serde_json::json!({
            "version": 1,
            "model_features": crate::sync::config::MODEL_FEATURES,
            "modules": [],
            "build_files": build_files,
        }))
        .unwrap()
    }

    #[cfg(unix)]
    fn stale(root: &Path, names: &[&str]) -> Freshness {
        Freshness::Stale {
            changed: names.iter().map(|name| root.join(name)).collect(),
        }
    }

    /// A build file that can't be read makes the model stale, whether or not a
    /// sync recorded it, and leads to no other input.
    #[cfg(unix)]
    #[test]
    fn freshness_finds_an_unreadable_build_input_stale() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("build.gradle"), "// root").unwrap();
        let recorded = model_with(&collect_build_file_hashes(root, None));
        assert_eq!(model_freshness(root, &recorded), Freshness::Current);

        // A link to itself was never recorded, and no user can open it.
        for name in [".vlie.toml", "pom.xml"] {
            let path = root.join(name);
            std::os::unix::fs::symlink(&path, &path).unwrap();
            assert_eq!(model_freshness(root, &recorded), stale(root, &[name]));
            fs::remove_file(path).unwrap();
        }

        fs::remove_file(root.join("build.gradle")).unwrap();
        let path = root.join("build.gradle");
        std::os::unix::fs::symlink(&path, &path).unwrap();
        assert_eq!(
            model_freshness(root, &recorded),
            stale(root, &["build.gradle"])
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_build_file_without_read_permission_is_stale_and_not_followed() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let script = root.join("build.gradle");
        fs::write(&script, "apply from: 'extra.txt'").unwrap();
        fs::write(root.join("extra.txt"), "// applied").unwrap();
        let model = model_with(&collect_build_file_hashes(root, None));
        fs::set_permissions(&script, fs::Permissions::from_mode(0o000)).unwrap();
        // The superuser reads it all the same.
        if fs::File::open(&script).is_ok() {
            return;
        }

        assert_eq!(hash_build_input(&script), BuildInput::Unreadable);
        // What it applied is no longer known to be an input.
        assert_eq!(
            model_freshness(root, &model),
            stale(root, &["build.gradle", "extra.txt"])
        );
        assert_eq!(
            model_freshness(root, &model_with(&BTreeMap::new())),
            stale(root, &["build.gradle"])
        );
        let referenced = referenced_build_inputs(root, [Path::new("build.gradle")]);
        assert!(referenced.is_empty(), "{referenced:?}");
    }

    /// A configuration that discovery passes over above the workspace is an
    /// input too, and so is its place while nothing is there.
    #[cfg(unix)]
    #[test]
    fn an_unreadable_inherited_configuration_is_stale() {
        let dir = tempfile::tempdir().unwrap();
        let parent = dir.path().canonicalize().unwrap();
        let root = parent.join("project");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("build.gradle"), "// root").unwrap();
        let model = model_with(&collect_build_file_hashes(&root, None));
        let config = parent.join(".vlie.toml");
        let (freshness, inputs) = check_model(&root, Some(&model));
        assert_eq!(freshness, Freshness::Current);
        assert!(inputs.files().any(|file| file == config), "{inputs:?}");

        std::os::unix::fs::symlink(&config, &config).unwrap();
        assert_eq!(
            model_freshness(&root, &model),
            Freshness::Stale {
                changed: vec![config]
            }
        );
    }

    /// The configuration is read as a build input is, by every loader.
    #[cfg(unix)]
    #[test]
    fn a_fifo_in_place_of_the_configuration_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let config = root.join(".vlie.toml");
        fs::write(&config, "[sync]\noffline = true").unwrap();
        let model = model_with(&collect_build_file_hashes(root, None));
        assert_eq!(model_freshness(root, &model), Freshness::Current);

        fs::remove_file(&config).unwrap();
        make_fifo(&config);
        assert!(crate::config::load(&config).is_err());
        assert!(crate::config::load_sync(&config).is_err());
        assert_eq!(model_freshness(root, &model), stale(root, &[".vlie.toml"]));
    }

    /// A device or a pipe is told from a file by its handle.
    #[cfg(windows)]
    #[test]
    fn a_device_or_named_pipe_is_not_a_regular_file() {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};

        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::Storage::FileSystem::PIPE_ACCESS_OUTBOUND;
        use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, PIPE_TYPE_BYTE};

        assert_eq!(hash_build_input(Path::new("NUL")), BuildInput::NotRegular);

        let name = format!(r"\\.\pipe\vlie-input-hash-{}", std::process::id());
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: the name ends in NUL and outlives the call, and no security
        // attributes are given.
        let handle = unsafe {
            CreateNamedPipeW(
                wide.as_ptr(),
                PIPE_ACCESS_OUTBOUND,
                PIPE_TYPE_BYTE,
                1,
                0,
                0,
                0,
                std::ptr::null(),
            )
        };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        // SAFETY: the handle was just created and nothing else owns it.
        let _server = unsafe { OwnedHandle::from_raw_handle(handle) };
        assert_eq!(hash_build_input(Path::new(&name)), BuildInput::NotRegular);
    }

    /// Records how much each read asks for.
    struct Measured {
        left: usize,
        largest_request: usize,
    }

    impl Read for Measured {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.largest_request = self.largest_request.max(buffer.len());
            let read = self.left.min(buffer.len());
            buffer[..read].fill(b'a');
            self.left -= read;
            Ok(read)
        }
    }

    #[test]
    fn a_large_input_is_hashed_through_a_bounded_buffer() {
        let size = 4 * 1024 * 1024 + 1;
        let mut input = Measured {
            left: size,
            largest_request: 0,
        };
        let streamed = digest(&mut input).unwrap();
        assert_eq!(input.left, 0);
        assert_eq!(input.largest_request, HASH_BUFFER_BYTES);
        let whole = xxhash_rust::xxh3::xxh3_64(&vec![b'a'; size]);
        assert_eq!(streamed, format!("{whole:016x}"));
    }
}
