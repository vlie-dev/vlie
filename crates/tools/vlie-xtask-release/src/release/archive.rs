// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release package-archive` and `verify-archive`: the server
//! archive of one platform.

use std::fs::{self, File};
use std::io;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde_json::Value;

use super::platforms::Platform;
use super::{checksums, macos, pair, run_command, sbom, smoke, version, zip_archive};
use vlie_xtask_core::actions;
use vlie_xtask_core::workspace::workspace_root;

const LICENSE: &str = "LICENSE";
const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";
/// The file beside a pair that says whether it is signed.
pub(super) const SIGNING: &str = "signing";

#[derive(Args)]
pub(crate) struct PackageArchiveArgs {
    /// The release platform, such as `linux-x64-glibc`.
    platform: String,
    version: String,
    /// The folder with both executables and the file `signing`.
    binaries: PathBuf,
    /// The folder for the archive, its inventory, and its signing record.
    out: PathBuf,
}

#[derive(Args)]
pub(crate) struct VerifyArchiveArgs {
    /// The folder with the archive and `SHA256SUMS`.
    directory: PathBuf,
    version: String,
    /// The release platform, which must be the one of this machine.
    platform: String,
    /// The recorded signing status. By default the one in `build-info.json`.
    #[arg(long)]
    signing: Option<String>,
    /// The subject of the certificate that signs the Windows executables.
    #[arg(long, env = "SIGNER_SUBJECT")]
    signer: Option<String>,
    /// A file for the line that says what was verified.
    #[arg(long)]
    result: Option<PathBuf>,
}

pub(super) fn run(args: &PackageArchiveArgs) -> Result<()> {
    let signing = args.binaries.join(SIGNING);
    let status = fs::read_to_string(&signing)
        .with_context(|| format!("{}: reading {}", args.platform, signing.display()))?;
    package(
        Platform::find(&args.platform)?,
        &args.version,
        &args.binaries,
        status.trim_end(),
        &args.out,
    )?;
    Ok(())
}

/// Packages the client and the engine in `binaries`, and returns the archive.
///
/// `out` also gets the `CycloneDX` inventory and a record of `signing`, such as
/// `unsigned`. Both need the lock file and the Cargo packages of this checkout,
/// and `cargo about` on the `PATH`.
pub fn package(
    platform: &Platform,
    version: &str,
    binaries: &Path,
    signing: &str,
    out: &Path,
) -> Result<PathBuf> {
    ensure!(
        !signing.is_empty(),
        "{} has no signing status",
        platform.name
    );
    let root = workspace_root()?;
    let stage = tempfile::tempdir()?;
    let mut entries = Vec::new();
    for binary in platform.binaries() {
        let source = binaries.join(binary);
        fs::copy(&source, stage.path().join(binary))
            .with_context(|| format!("{}: copying {}", platform.name, source.display()))?;
        entries.push(PathBuf::from(binary));
    }
    fs::copy(root.join(LICENSE), stage.path().join(LICENSE)).context("copying LICENSE")?;
    fs::write(stage.path().join(NOTICES), notices(&root, platform)?)?;
    entries.extend([LICENSE, NOTICES].map(PathBuf::from));

    fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    sbom::write_server(
        &root,
        platform.target,
        version,
        &out.join(platform.inventory(version)),
    )?;
    let archive = out.join(platform.archive(version));
    if platform.is_windows() {
        zip_archive::create_zip(&archive, stage.path(), &entries)?;
    } else {
        create_tar(&archive, stage.path(), &entries)?;
    }
    fs::write(out.join(platform.signing()), format!("{signing}\n"))?;
    let _ = writeln!(std::io::stdout(), "{}: {signing}", archive.display());
    Ok(archive)
}

fn notices(root: &Path, platform: &Platform) -> Result<Vec<u8>> {
    let output = Command::new(std::env::current_exe()?)
        .args(["server-notices", "--target", platform.target])
        .current_dir(root)
        .stderr(Stdio::inherit())
        .output()?;
    ensure!(
        output.status.success() && !output.stdout.trim_ascii().is_empty(),
        "{}: no third-party notices",
        platform.name
    );
    Ok(output.stdout)
}

/// Writes a `.tar.gz` whose files belong to root. The executables get their
/// mode here, because an artifact download drops it. The same content gives the
/// same archive: it records no time, owner, or umask of this machine.
fn create_tar(archive: &Path, stage: &Path, entries: &[PathBuf]) -> Result<()> {
    let folder = archive.parent().context("the archive has no folder")?;
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        // Those of any new file, where a temporary one is private.
        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    // Moved when it is complete, so a failure leaves no part of an archive.
    let file = builder
        .tempfile_in(folder)
        .with_context(|| format!("creating a file in {}", folder.display()))?;
    let mut tar = tar::Builder::new(GzEncoder::new(file, Compression::default()));
    for entry in entries {
        let mut source = File::open(stage.join(entry))?;
        let mut header = tar::Header::new_gnu();
        header.set_size(source.metadata()?.len());
        header.set_mtime(0);
        header.set_uid(0);
        header.set_gid(0);
        let text = [LICENSE, NOTICES]
            .iter()
            .any(|name| entry == Path::new(name));
        header.set_mode(if text { 0o644 } else { 0o755 });
        tar.append_data(&mut header, entry, &mut source)
            .with_context(|| format!("adding {}", entry.display()))?;
    }
    let file = tar.into_inner()?.finish()?;
    file.persist(archive)
        .with_context(|| format!("creating {}", archive.display()))?;
    Ok(())
}

pub(super) fn verify(args: &VerifyArchiveArgs) -> Result<()> {
    let platform = Platform::find(&args.platform)?;
    let line = verify_archive(platform, args).with_context(|| platform.name)?;
    let _ = writeln!(std::io::stdout(), "{line}");
    if let Some(result) = &args.result {
        if let Some(parent) = result.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(result, format!("{line}\n"))?;
        actions::summary(&line)?;
    }
    Ok(())
}

/// Checks the archive as its recipient would, and says what was verified.
fn verify_archive(platform: &Platform, args: &VerifyArchiveArgs) -> Result<String> {
    version::parse(&args.version)?;
    let status = match &args.signing {
        Some(status) => status.clone(),
        None => recorded_status(&args.directory, platform)?,
    };
    let signed = is_signed(platform, &status)?;
    let name = platform.archive(&args.version);
    let archive = args.directory.join(&name);
    ensure!(archive.is_file(), "{name} is missing");
    checksums::check_file(&args.directory, &name)?;
    if !signed && !platform.name.starts_with("linux-") {
        let _ = writeln!(
            std::io::stdout(),
            "::warning title=Unverified binary::{} is {status}, so there is no signature to verify",
            platform.name
        );
    }

    let work = tempfile::tempdir()?;
    extract(&archive, work.path(), platform)?;
    let [client, engine] = platform.binaries().map(|binary| work.path().join(binary));
    let mut system = String::new();
    if platform.is_macos() {
        system = macos::verify(platform, &[&client, &engine], signed)?;
    } else if signed {
        let signer = args
            .signer
            .as_deref()
            .filter(|signer| !signer.is_empty())
            .context("no signer to look for in the signatures")?;
        let script = workspace_root()?.join("tools/verify-windows-release.ps1");
        let mut command = Command::new("pwsh");
        command.args(["-NoProfile", "-File"]).arg(script);
        command.arg("-Archive").arg(&archive);
        command.args(["-Subject", signer]);
        run_command("the check of the signatures", &mut command)?;
    }
    pair::verify(&client, &engine, &args.version)?;
    smoke::check(&client).context("release smoke test failed")?;
    let (name, version) = (platform.name, &args.version);
    Ok(if signed && platform.is_macos() {
        format!(
            "{name} verified on {system}: both binaries are signed, hardened, notarized, and report the same build"
        )
    } else if signed {
        format!("{name} verified: both binaries are signed and report the same build")
    } else {
        format!(
            "{name} not verified: the pair is unsigned; its checksum matches and vlie {version} runs"
        )
    })
}

fn recorded_status(directory: &Path, platform: &Platform) -> Result<String> {
    let path = directory.join("build-info.json");
    let text = fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let info: Value = serde_json::from_str(&text).context("parsing build-info.json")?;
    info["signing"][platform.name]
        .as_str()
        .map(str::to_owned)
        .context("build-info.json has no signing status")
}

fn is_signed(platform: &Platform, status: &str) -> Result<bool> {
    let signed = if platform.is_macos() {
        Some(macos::SIGNED)
    } else if platform.is_windows() {
        Some("signed")
    } else {
        None
    };
    if signed == Some(status) {
        return Ok(true);
    }
    ensure!(status == "unsigned", "unknown signing status '{status}'");
    Ok(false)
}

/// Unpacks an archive that must hold the pair, the license, and the notices at
/// its root, and nothing else.
fn extract(archive: &Path, out: &Path, platform: &Platform) -> Result<()> {
    let mut entries = Vec::new();
    if platform.is_windows() {
        let mut zip = zip::ZipArchive::new(File::open(archive)?)?;
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index)?;
            let name = entry.name()?.into_owned();
            let target = target(out, &name, entry.is_file())?;
            entries.push(name);
            io::copy(&mut entry, &mut File::create(target)?)?;
        }
    } else {
        let mut tar = tar::Archive::new(GzDecoder::new(File::open(archive)?));
        for entry in tar.entries()? {
            let mut entry = entry?;
            let name = entry.path()?.to_string_lossy().into_owned();
            let target = target(out, &name, entry.header().entry_type().is_file())?;
            if platform.binaries().contains(&name.as_str()) {
                ensure!(
                    entry.header().mode()? & 0o111 == 0o111,
                    "{name} is not executable in the archive"
                );
            }
            entry.unpack(target)?;
            entries.push(name);
        }
    }
    entries.sort();
    let mut expected: Vec<&str> = platform.binaries().to_vec();
    expected.extend([LICENSE, NOTICES]);
    expected.sort_unstable();
    ensure!(
        entries == expected,
        "unexpected root contents: {}",
        entries.join(", ")
    );
    Ok(())
}

fn target(out: &Path, name: &str, is_file: bool) -> Result<PathBuf> {
    if !is_file || name.contains(['/', '\\', ':']) || name == ".." {
        bail!("unexpected archive entry {name}");
    }
    Ok(out.join(name))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    fn stage(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for file in files {
            fs::write(dir.path().join(file), file).unwrap();
        }
        dir
    }

    fn entries(files: &[&str]) -> Vec<PathBuf> {
        files.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn an_archive_holds_the_pair_the_license_and_the_notices() {
        for (name, files) in [
            ("darwin-x64", ["vlie", "vlied", LICENSE, NOTICES]),
            ("win32-x64", ["vlie.exe", "vlied.exe", LICENSE, NOTICES]),
        ] {
            let platform = Platform::find(name).unwrap();
            let (from, to) = (stage(&files), stage(&[]));
            let write = |files: &[&str]| {
                let archive = from.path().join(platform.archive("1.2.3"));
                if platform.is_windows() {
                    zip_archive::create_zip(&archive, from.path(), &entries(files)).unwrap();
                } else {
                    create_tar(&archive, from.path(), &entries(files)).unwrap();
                }
                archive
            };
            extract(&write(&files), to.path(), platform).unwrap();
            for file in files {
                assert_eq!(fs::read_to_string(to.path().join(file)).unwrap(), file);
            }
            assert!(extract(&write(&files[1..]), to.path(), platform).is_err());
        }
    }

    #[test]
    fn an_archive_belongs_to_root_and_its_pair_is_executable() {
        let from = stage(&["vlie", LICENSE]);
        let archive = from.path().join("a.tar.gz");
        create_tar(&archive, from.path(), &entries(&["vlie", LICENSE])).unwrap();
        let mut tar = tar::Archive::new(GzDecoder::new(File::open(archive).unwrap()));
        let headers: Vec<_> = tar
            .entries()
            .unwrap()
            .map(|entry| {
                let header = entry.unwrap().header().clone();
                (
                    header.mode().unwrap(),
                    header.uid().unwrap(),
                    header.gid().unwrap(),
                )
            })
            .collect();
        assert_eq!(headers, [(0o755, 0, 0), (0o644, 0, 0)]);
    }

    #[test]
    fn an_archive_depends_only_on_the_content_of_its_files() {
        for (name, file) in [("darwin-x64", "vlie"), ("win32-x64", "vlie.exe")] {
            let platform = Platform::find(name).unwrap();
            let [first, second] = [1_000_000_000, 1_500_000_000].map(|seconds| {
                let from = stage(&[file, LICENSE]);
                for file in [file, LICENSE] {
                    let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
                    let file = File::options().write(true).open(from.path().join(file));
                    file.unwrap().set_modified(modified).unwrap();
                }
                let archive = from.path().join(platform.archive("1.2.3"));
                let entries = entries(&[file, LICENSE]);
                if platform.is_windows() {
                    zip_archive::create_zip(&archive, from.path(), &entries).unwrap();
                } else {
                    create_tar(&archive, from.path(), &entries).unwrap();
                }
                fs::read(archive).unwrap()
            });
            assert!(first == second, "{name}");
        }
    }

    /// What a failed run leaves behind could be uploaded as the archive.
    #[test]
    fn an_interrupted_archive_leaves_no_file() {
        let (from, to) = (stage(&["vlie"]), stage(&[]));
        let archive = to.path().join("a.tar.gz");
        assert!(create_tar(&archive, from.path(), &entries(&["vlie", LICENSE])).is_err());
        assert_eq!(fs::read_dir(to.path()).unwrap().count(), 0);
    }

    #[test]
    fn an_entry_outside_the_root_is_refused() {
        for name in ["../vlie", "bin/vlie", r"..\vlie", "C:vlie", ".."] {
            assert!(target(Path::new("/out"), name, true).is_err(), "{name}");
        }
        assert!(target(Path::new("/out"), "vlie", false).is_err());
    }

    #[test]
    fn each_system_has_its_own_word_for_signed() {
        let signed =
            |platform: &str, status: &str| is_signed(Platform::find(platform).unwrap(), status);
        assert!(signed("darwin-x64", "signed and notarized").unwrap());
        assert!(signed("win32-x64", "signed").unwrap());
        assert!(!signed("linux-x64-glibc", "unsigned").unwrap());
        assert!(!signed("win32-arm64", "unsigned").unwrap());
        for (platform, status) in [
            ("darwin-x64", "signed"),
            ("win32-x64", "signed and notarized"),
            ("linux-x64-glibc", "signed"),
            ("darwin-arm64", ""),
        ] {
            assert!(signed(platform, status).is_err(), "{platform} {status}");
        }
    }
}
