// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! `cargo xtask release package-archive` and `verify-archive`: the server
//! archive of one platform.

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail, ensure};
use clap::Args;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde_json::Value;

use super::commands::{Commands, SystemCommands, run as run_command};
use super::platforms::Platform;
use super::{checksums, macos, pair, sbom, smoke, version, zip_archive};
use vlie_xtask_core::actions;
use vlie_xtask_core::filesystem::effects::FileSystem;
use vlie_xtask_core::filesystem::{OsFiles, ReadFileSystem};
use vlie_xtask_core::workspace::workspace_root;

pub const LICENSE: &str = "LICENSE";
pub const NOTICES: &str = "THIRD-PARTY-NOTICES.txt";
/// The file beside a pair that says whether it is signed.
pub const SIGNING: &str = "signing";

#[derive(Args)]
pub struct PackageArchiveArgs {
    /// The release platform, such as `linux-x64-glibc`.
    platform: String,
    version: String,
    /// The folder with both executables and the file `signing`.
    binaries: PathBuf,
    /// The folder for the archive, its inventory, and its signing record.
    out: PathBuf,
}

#[derive(Args)]
pub struct VerifyArchiveArgs {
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

pub fn run(args: &PackageArchiveArgs) -> Result<()> {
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
    let root = workspace_root()?;
    let stage = tempfile::tempdir()?;
    let current_exe = std::env::current_exe()?;
    package_with(
        &mut SystemArchive(OsFiles),
        &PackageInput {
            platform,
            version,
            binaries,
            signing,
            out,
            root: &root,
            stage: stage.path(),
            xtask: &current_exe,
        },
    )
}

/// Inputs to the release archive and inventory packaging workflow.
pub struct PackageInput<'a> {
    /// Native archive target.
    pub platform: &'a Platform,
    /// Release version.
    pub version: &'a str,
    /// Directory containing the candidate executables.
    pub binaries: &'a Path,
    /// Recorded platform signing status.
    pub signing: &'a str,
    /// Destination for the archive and inventory.
    pub out: &'a Path,
    /// Workspace containing the license.
    pub root: &'a Path,
    /// Private directory used to assemble the archive.
    pub stage: &'a Path,
    /// Executable that generates third-party notices.
    pub xtask: &'a Path,
}

/// Inventory and archive serialization effects used after staging the files.
pub trait PackageIo: Commands {
    /// File operations for staging the pair.
    fn files(&mut self) -> &mut impl FileSystem;
    /// Writes the target server inventory.
    ///
    /// # Errors
    ///
    /// Inventory generation or writing fails.
    fn inventory(&mut self, root: &Path, target: &str, version: &str, out: &Path) -> Result<()>;
    /// Serializes the staged root entries.
    ///
    /// # Errors
    ///
    /// Reading or writing the archive fails.
    fn write_archive(
        &mut self,
        platform: &Platform,
        archive: &Path,
        stage: &Path,
        entries: &[PathBuf],
    ) -> Result<()>;
}

struct SystemArchive(OsFiles);

impl Commands for SystemArchive {
    fn status(
        &mut self,
        command: &mut Command,
        timeout: Option<std::time::Duration>,
    ) -> Result<std::process::ExitStatus> {
        SystemCommands.status(command, timeout)
    }

    fn output(
        &mut self,
        command: &mut Command,
        timeout: Option<std::time::Duration>,
    ) -> Result<std::process::Output> {
        SystemCommands.output(command, timeout)
    }
}

impl PackageIo for SystemArchive {
    fn files(&mut self) -> &mut impl FileSystem {
        &mut self.0
    }
    fn inventory(&mut self, root: &Path, target: &str, version: &str, out: &Path) -> Result<()> {
        sbom::write_server(root, target, version, out)
    }
    fn write_archive(
        &mut self,
        platform: &Platform,
        archive: &Path,
        stage: &Path,
        entries: &[PathBuf],
    ) -> Result<()> {
        if platform.is_windows() {
            zip_archive::create_zip(archive, stage, entries)
        } else {
            create_tar(archive, stage, entries)
        }
    }
}

/// Stages exactly the pair, license, and generated notices, followed by its
/// inventory, archive, and signing record.
///
/// # Errors
///
/// A source file, signing status, external command, or output is invalid.
pub fn package_with(io: &mut impl PackageIo, input: &PackageInput<'_>) -> Result<PathBuf> {
    let PackageInput {
        platform,
        version,
        binaries,
        signing,
        out,
        root,
        stage,
        xtask,
    } = *input;
    ensure!(
        !signing.is_empty(),
        "{} has no signing status",
        platform.name
    );
    is_signed(platform, signing)?;
    let mut entries = Vec::new();
    for binary in platform.binaries() {
        let source = binaries.join(binary);
        io.files()
            .copy_file(&source, &stage.join(binary))
            .with_context(|| format!("{}: copying {}", platform.name, source.display()))?;
        entries.push(PathBuf::from(binary));
    }
    io.files()
        .copy_file(&root.join(LICENSE), &stage.join(LICENSE))
        .context("copying LICENSE")?;
    let output = io.output(
        Command::new(xtask)
            .args(["server-notices", "--target", platform.target])
            .current_dir(root)
            .stderr(Stdio::inherit()),
        None,
    )?;
    ensure!(
        output.status.success() && !output.stdout.trim_ascii().is_empty(),
        "{}: no third-party notices",
        platform.name
    );
    io.files().write(&stage.join(NOTICES), &output.stdout)?;
    entries.extend([LICENSE, NOTICES].map(PathBuf::from));
    io.files()
        .create_dir_all(out)
        .with_context(|| format!("creating {}", out.display()))?;
    io.inventory(
        root,
        platform.target,
        version,
        &out.join(platform.inventory(version)),
    )?;
    let archive = out.join(platform.archive(version));
    io.write_archive(platform, &archive, stage, &entries)?;
    io.files().write(
        &out.join(platform.signing()),
        format!("{signing}\n").as_bytes(),
    )?;
    let _ = writeln!(std::io::stdout(), "{}: {signing}", platform.name);
    Ok(archive)
}

/// Writes a `.tar.gz` whose files belong to root. The executables get their
/// mode here, because an artifact download drops it. The same content gives the
/// same archive: it records no time, owner, or umask of this machine.
pub fn create_tar(archive: &Path, stage: &Path, entries: &[PathBuf]) -> Result<()> {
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

pub fn verify(args: &VerifyArchiveArgs) -> Result<()> {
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
    let work = tempfile::tempdir()?;
    verify_with(
        &mut SystemArchive(OsFiles),
        &VerifyInput {
            platform,
            directory: &args.directory,
            version: &args.version,
            signing: args.signing.as_deref(),
            signer: args.signer.as_deref(),
            work: work.path(),
        },
    )
}

/// Inputs to the verification of an already assembled archive.
pub struct VerifyInput<'a> {
    /// Native archive target.
    pub platform: &'a Platform,
    /// Directory of downloaded release assets.
    pub directory: &'a Path,
    /// Expected release version.
    pub version: &'a str,
    /// Optional explicit signing status.
    pub signing: Option<&'a str>,
    /// Expected Windows certificate subject.
    pub signer: Option<&'a str>,
    /// Private extraction directory.
    pub work: &'a Path,
}

/// Effects used to verify an archive on its recipient's platform.
pub trait VerifyIo: Commands {
    /// Reads the release records and assets.
    fn files(&self) -> &impl ReadFileSystem;
    /// Checks the archive against the checksum manifest.
    ///
    /// # Errors
    ///
    /// The asset or checksum is missing or differs.
    fn checksum(&mut self, directory: &Path, name: &str) -> Result<()>;
    /// Extracts the archive to the work directory.
    ///
    /// # Errors
    ///
    /// The contents are malformed or extraction fails.
    fn extract(&mut self, archive: &Path, out: &Path, platform: &Platform) -> Result<()>;
    /// Checks native architecture and any required signatures.
    ///
    /// # Errors
    ///
    /// Architecture or signature verification fails.
    fn verify_mac(
        &mut self,
        platform: &Platform,
        binaries: &[&Path],
        signature: macos::SignatureCheck,
    ) -> Result<String>;
    /// Resolves the Windows signature verification script.
    ///
    /// # Errors
    ///
    /// The script cannot be located.
    fn windows_script(&self) -> Result<PathBuf>;
    /// Verifies the pair version and build identity.
    ///
    /// # Errors
    ///
    /// Either executable reports invalid metadata.
    fn verify_pair(&mut self, client: &Path, engine: &Path, version: &str) -> Result<()>;
    /// Exercises CLI and LSP diagnostics.
    ///
    /// # Errors
    ///
    /// The candidate cannot complete the smoke protocol.
    fn smoke(&mut self, client: &Path) -> Result<()>;
}

impl VerifyIo for SystemArchive {
    fn files(&self) -> &impl ReadFileSystem {
        &self.0
    }
    fn checksum(&mut self, directory: &Path, name: &str) -> Result<()> {
        checksums::check_file(directory, name)
    }
    fn extract(&mut self, archive: &Path, out: &Path, platform: &Platform) -> Result<()> {
        extract(archive, out, platform)
    }
    fn verify_mac(
        &mut self,
        platform: &Platform,
        binaries: &[&Path],
        signature: macos::SignatureCheck,
    ) -> Result<String> {
        macos::verify(platform, binaries, signature)
    }
    fn windows_script(&self) -> Result<PathBuf> {
        Ok(workspace_root()?.join("tools/verify-windows-release.ps1"))
    }
    fn verify_pair(&mut self, client: &Path, engine: &Path, version: &str) -> Result<()> {
        pair::verify(client, engine, version)
    }
    fn smoke(&mut self, client: &Path) -> Result<()> {
        smoke::check(client)
    }
}

/// Checks archive identity, signing, and the installed pair's smoke test.
///
/// # Errors
///
/// The archive or its recorded provenance is invalid, or a verification fails.
pub fn verify_with(io: &mut impl VerifyIo, input: &VerifyInput<'_>) -> Result<String> {
    let VerifyInput {
        platform,
        directory,
        version,
        signing,
        signer,
        work,
    } = *input;
    version::parse(version)?;
    let status = match signing {
        Some(status) => status.to_owned(),
        None => recorded_status(io.files(), directory, platform)?,
    };
    let signed = is_signed(platform, &status)?;
    let name = platform.archive(version);
    let archive = directory.join(&name);
    ensure!(io.files().file_len(&archive).is_some(), "{name} is missing");
    io.checksum(directory, &name)?;
    if !signed && !platform.name.starts_with("linux-") {
        let _ = writeln!(
            std::io::stdout(),
            "::warning title=Unverified binary::{} is {status}, so there is no signature to verify",
            platform.name
        );
    }
    io.extract(&archive, work, platform)?;
    let [client, engine] = platform.binaries().map(|binary| work.join(binary));
    let mut system = String::new();
    if platform.is_macos() {
        system = io.verify_mac(
            platform,
            &[&client, &engine],
            if signed {
                macos::SignatureCheck::Signed
            } else {
                macos::SignatureCheck::Unsigned
            },
        )?;
    } else if signed {
        let signer = signer
            .filter(|signer| !signer.is_empty())
            .context("no signer to look for in the signatures")?;
        let script = io.windows_script()?;
        let mut command = Command::new("pwsh");
        command.args(["-NoProfile", "-File"]).arg(script);
        command.arg("-Archive").arg(&archive);
        command.args(["-Subject", signer]);
        run_command(io, "the check of the signatures", &mut command)?;
    }
    io.verify_pair(&client, &engine, version)?;
    io.smoke(&client).context("release smoke test failed")?;
    let name = platform.name;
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

fn recorded_status(
    files: &impl ReadFileSystem,
    directory: &Path,
    platform: &Platform,
) -> Result<String> {
    let path = directory.join("build-info.json");
    let text = files
        .read_text(&path)
        .with_context(|| format!("reading {}", path.display()))?;
    let info: Value = serde_json::from_str(&text).context("parsing build-info.json")?;
    info["signing"][platform.name]
        .as_str()
        .map(str::to_owned)
        .context("build-info.json has no signing status")
}

pub fn is_signed(platform: &Platform, status: &str) -> Result<bool> {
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
pub fn extract(archive: &Path, out: &Path, platform: &Platform) -> Result<()> {
    extract_with(File::open(archive)?, platform, |name, reader, mode| {
        let target = target(out, name, true)?;
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)?;
        io::copy(reader, &mut file)?;
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(mode & 0o777))?;
        }
        #[cfg(not(unix))]
        let _ = mode;
        Ok(())
    })
}

/// Reads an archive and streams its verified root entries to the supplied sink.
/// An unknown, duplicate, non-file, or non-executable entry is rejected before
/// the sink is called for it. No links or extra entries may be extracted.
///
/// # Errors
///
/// Malformed contents, missing entries, or a failed sink.
pub fn extract_with(
    source: impl Read + Seek,
    platform: &Platform,
    mut write: impl FnMut(&str, &mut dyn Read, Option<u32>) -> Result<()>,
) -> Result<()> {
    let mut remaining: BTreeSet<_> = platform
        .binaries()
        .into_iter()
        .chain([LICENSE, NOTICES])
        .collect();
    let mut admit = |name: &str, file: bool| -> Result<()> {
        ensure!(
            file && super::is_root_name(name),
            "unexpected archive entry {name}"
        );
        ensure!(remaining.remove(name), "unexpected root contents: {name}");
        Ok(())
    };
    if platform.is_windows() {
        let mut zip = zip::ZipArchive::new(source)?;
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index)?;
            let name = entry.name()?.into_owned();
            let mode = entry.unix_mode().unwrap_or(0);
            let kind = mode & 0o170000;
            admit(&name, entry.is_file() && matches!(kind, 0 | 0o100000))?;
            write(&name, &mut entry, None)?;
        }
    } else {
        let mut tar = tar::Archive::new(GzDecoder::new(source));
        for entry in tar.entries()? {
            let mut entry = entry?;
            let name = entry
                .path()?
                .to_str()
                .context("non-UTF-8 archive name")?
                .to_owned();
            admit(&name, entry.header().entry_type().is_file())?;
            let mode = entry.header().mode()?;
            if platform.binaries().contains(&name.as_str()) {
                ensure!(
                    mode & 0o111 == 0o111,
                    "{name} is not executable in the archive"
                );
            }
            write(&name, &mut entry, Some(mode))?;
        }
    }
    ensure!(
        remaining.is_empty(),
        "unexpected root contents: missing {remaining:?}"
    );
    Ok(())
}

pub fn target(out: &Path, name: &str, is_file: bool) -> Result<PathBuf> {
    if !is_file || !super::is_root_name(name) {
        bail!("unexpected archive entry {name}");
    }
    Ok(out.join(name))
}
