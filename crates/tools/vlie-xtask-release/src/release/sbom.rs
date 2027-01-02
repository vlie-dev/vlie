// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CycloneDX 1.5 inventories of the server and packaged extension.

use super::{
    commands::{Commands, SystemCommands},
    output_with,
};
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::{Args, Subcommand};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use regex::Regex;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write as _,
    io::Write as _,
    path::{Path, PathBuf},
};
use uuid::Uuid;
use vlie_xtask_core::filesystem::{OsFiles, effects::FileSystem};

// Python's URL quoting leaves ASCII letters, digits, -._~ and slash intact.
const URL_ENCODE: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'!')
    .add(b'"')
    .add(b'#')
    .add(b'$')
    .add(b'%')
    .add(b'&')
    .add(b'\'')
    .add(b'(')
    .add(b')')
    .add(b'*')
    .add(b'+')
    .add(b',')
    .add(b':')
    .add(b';')
    .add(b'<')
    .add(b'=')
    .add(b'>')
    .add(b'?')
    .add(b'@')
    .add(b'[')
    .add(b'\\')
    .add(b']')
    .add(b'^')
    .add(b'`')
    .add(b'{')
    .add(b'|')
    .add(b'}');

/// Arguments for `cargo xtask release-sbom`.
#[derive(Args)]
pub struct SbomArgs {
    #[command(subcommand)]
    command: Inventory,
}

#[derive(Subcommand)]
enum Inventory {
    Vsix {
        #[arg(long)]
        server_sbom: PathBuf,
        #[arg(long)]
        package_lock: Option<PathBuf>,
        #[arg(long)]
        platform: String,
        #[arg(long)]
        version: String,
        #[arg(long)]
        out: PathBuf,
    },
}

/// Generates CycloneDX release inventories.
pub fn run(args: SbomArgs) -> Result<()> {
    let root = vlie_xtask_core::workspace::workspace_root()?;
    match args.command {
        Inventory::Vsix {
            server_sbom,
            package_lock,
            platform,
            version,
            out,
        } => write_vsix_with(
            &mut OsFiles,
            &server_sbom,
            &package_lock.unwrap_or_else(|| root.join("editors/vscode/package-lock.json")),
            &out,
            &version,
            &platform,
        ),
    }
}

/// Writes the inventory of the server that `Cargo.lock` describes.
pub(super) fn write_server(root: &Path, target: &str, version: &str, out: &Path) -> Result<()> {
    write_server_with(
        &mut OsFiles,
        &mut SystemCommands,
        root,
        target,
        version,
        out,
    )
}

/// Builds the server inventory from the locked Cargo graph and linked target
/// dependency tree, then writes it to the supplied filesystem.
///
/// # Errors
///
/// Cargo, its returned data, the lockfile, or the inventory output is invalid.
pub fn write_server_with(
    files: &mut dyn FileSystem,
    io: &mut impl Commands,
    root: &Path,
    target: &str,
    version: &str,
    out: &Path,
) -> Result<()> {
    let metadata: Value = serde_json::from_str(&output_with(
        io,
        root,
        "cargo",
        &[
            "metadata",
            "--locked",
            "--format-version",
            "1",
            "--filter-platform",
            target,
        ],
    )?)?;
    let tree = output_with(
        io,
        root,
        "cargo",
        &[
            "tree", "--locked", "-p", "vlied", "-e", "normal", "--target", target, "--prefix",
            "none", "--format", "{p}",
        ],
    )?;
    let mut bom = server(
        &metadata,
        &metadata["resolve"],
        version,
        Some(&parse_tree(&tree)?),
    )?;
    lock_checksums(&mut bom, &files.read_text(&root.join("Cargo.lock"))?)?;
    write(files, &bom, out)
}

/// Builds and writes the VSIX inventory from the server inventory and npm lock.
///
/// # Errors
///
/// An input cannot be parsed, packages or digests are invalid, or writing fails.
pub fn write_vsix_with(
    files: &mut dyn FileSystem,
    server_path: &Path,
    lock_path: &Path,
    out: &Path,
    version: &str,
    platform: &str,
) -> Result<()> {
    let server = read_json(files, server_path)?;
    let lock = read_json(files, lock_path)?;
    write(files, &vsix(&server, &lock, version, platform)?, out)
}

fn write(files: &mut dyn FileSystem, bom: &Value, out: &Path) -> Result<()> {
    files.write(
        out,
        format!("{}\n", serde_json::to_string_pretty(bom)?).as_bytes(),
    )?;
    let _ = writeln!(
        std::io::stdout(),
        "{}: {} components",
        out.display(),
        array(&bom["components"])?.len()
    );
    Ok(())
}

fn read_json(files: &dyn FileSystem, path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&files.read_bytes(path)?)?)
}

fn str_field<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .with_context(|| format!("missing {key}"))
}

pub fn array(value: &Value) -> Result<&Vec<Value>> {
    value.as_array().context("expected JSON array")
}

fn purl(kind: &str, name: &str, version: &str) -> String {
    format!(
        "pkg:{kind}/{}@{version}",
        utf8_percent_encode(name, URL_ENCODE)
    )
}

fn component(kind: &str, name: &str, version: &str, license: Option<&str>) -> Value {
    let reference = purl(kind, name, version);
    let mut entry = json!({"type": "library", "bom-ref": reference, "name": name, "version": version, "purl": reference, "scope": "required"});
    if let Some(license) = license.filter(|s| !s.is_empty()) {
        entry["licenses"] = json!([{"expression": license.replace('/', " OR ")}]);
    }
    entry
}

fn document(
    subject: &str,
    version: &str,
    components: Vec<Value>,
    mut dependencies: Vec<Value>,
) -> Result<Value> {
    let mut unique = BTreeMap::new();
    for entry in components {
        let reference = str_field(&entry, "bom-ref")?.to_owned();
        if let Some(previous) = unique.get(&reference) {
            ensure!(previous == &entry, "conflicting components for {reference}");
        } else {
            unique.insert(reference, entry);
        }
    }
    dependencies.sort_by(|a, b| a["ref"].as_str().cmp(&b["ref"].as_str()));
    let mut bom = json!({
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "metadata": {
            "component": {"type": "application", "bom-ref": purl("generic", subject, version), "name": subject, "version": version},
            "tools": {"components": [{"type": "application", "name": "cargo xtask release-sbom"}]}
        },
        "components": unique.into_values().collect::<Vec<_>>(), "dependencies": dependencies
    });
    serial(&mut bom)?;
    Ok(bom)
}

fn serial(bom: &mut Value) -> Result<()> {
    bom.as_object_mut()
        .context("expected BOM object")?
        .remove("serialNumber");
    let mut hasher = Sha1::new();
    hasher.update(Uuid::NAMESPACE_URL.as_bytes());
    hasher.update(serde_json::to_string(bom)?.as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0; 16];
    bytes.copy_from_slice(&digest[..16]);
    bytes[6] = (bytes[6] & 0x0f) | 0x50;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let id = Uuid::from_bytes(bytes);
    bom["serialNumber"] = json!(format!("urn:uuid:{id}"));
    Ok(())
}

fn normal(dep: &Value) -> bool {
    dep["dep_kinds"]
        .as_array()
        .is_some_and(|kinds| kinds.iter().any(|kind| kind["kind"].is_null()))
}

pub fn parse_tree(text: &str) -> Result<BTreeSet<(String, String)>> {
    Ok(Regex::new(r"(?m)^(\S+) v(\S+)")?
        .captures_iter(text)
        .map(|m| (m[1].to_owned(), m[2].to_owned()))
        .collect())
}

pub fn server(
    metadata: &Value,
    resolve: &Value,
    version: &str,
    linked: Option<&BTreeSet<(String, String)>>,
) -> Result<Value> {
    let packages = array(&metadata["packages"])?
        .iter()
        .map(|p| Ok((str_field(p, "id")?, p)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let nodes = array(&resolve["nodes"])?
        .iter()
        .map(|p| Ok((str_field(p, "id")?, p)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let mut roots = Vec::new();
    for name in ["vlie", "vlied"] {
        let mut found = packages
            .iter()
            .filter(|(_, p)| p["name"] == name && p["source"].is_null());
        let (id, _) = found
            .next()
            .context("the server inventory requires the vlie and vlied workspace packages")?;
        ensure!(
            found.next().is_none(),
            "more than one workspace package named {name}"
        );
        roots.push(*id);
    }
    let mut seen: BTreeSet<_> = roots.iter().copied().collect();
    let mut work = roots.clone();
    while let Some(id) = work.pop() {
        let node = nodes.get(id).context("missing resolve node")?;
        for dep in array(&node["deps"])? {
            let pkg = str_field(dep, "pkg")?;
            let data = packages.get(pkg).context("missing package")?;
            let known = linked.is_none_or(|set| {
                set.contains(&(
                    data["name"].as_str().unwrap_or_default().to_owned(),
                    data["version"].as_str().unwrap_or_default().to_owned(),
                ))
            });
            if normal(dep) && known && seen.insert(pkg) {
                work.push(pkg);
            }
        }
    }
    if let Some(linked) = linked {
        let found = seen
            .iter()
            .map(|id| {
                let p = packages.get(id).context("missing package")?;
                Ok((str_field(p, "name")?, str_field(p, "version")?))
            })
            .collect::<Result<BTreeSet<_>>>()?;
        let listed: BTreeSet<_> = linked
            .iter()
            .map(|(name, version)| (name.as_str(), version.as_str()))
            .collect();
        let apart: Vec<_> = found
            .symmetric_difference(&listed)
            .map(|(name, version)| format!("{name} {version}"))
            .collect();
        ensure!(
            apart.is_empty(),
            "cargo tree and cargo metadata disagree on the linked crates: {}",
            apart.join(", ")
        );
    }
    let mut refs = BTreeMap::new();
    let mut components = Vec::new();
    for id in &seen {
        let p = packages.get(id).context("missing package")?;
        let mut entry = component(
            "cargo",
            str_field(p, "name")?,
            str_field(p, "version")?,
            p["license"].as_str(),
        );
        if p["source"].is_null() {
            entry["properties"] = json!([{"name":"vlie:source","value":"workspace"}]);
        }
        refs.insert(*id, str_field(&entry, "bom-ref")?.to_owned());
        components.push(entry);
    }
    let mut dependencies = Vec::new();
    for id in &seen {
        let node = nodes.get(id).context("missing resolve node")?;
        let mut deps = Vec::new();
        for dep in array(&node["deps"])? {
            if normal(dep)
                && let Some(reference) = refs.get(str_field(dep, "pkg")?)
            {
                deps.push(reference);
            }
        }
        deps.sort();
        deps.dedup();
        dependencies
            .push(json!({"ref":refs.get(id).context("missing component")?, "dependsOn":deps}));
    }
    let mut root_refs = roots
        .iter()
        .filter_map(|id| refs.get(id))
        .collect::<Vec<_>>();
    root_refs.sort();
    dependencies.push(json!({"ref":purl("generic","vlie",version), "dependsOn":root_refs}));
    document("vlie", version, components, dependencies)
}

/// Adds the checksum of each crate outside the workspace from `Cargo.lock`.
pub fn lock_checksums(bom: &mut Value, lock: &str) -> Result<()> {
    let lock: toml::Value = toml::from_str(lock)?;
    let mut checksums = BTreeMap::new();
    for pkg in lock
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        let field = |key: &str| pkg.get(key).and_then(toml::Value::as_str);
        if let Some(checksum) = field("checksum") {
            let name = field("name").context("missing package name")?;
            let version = field("version").context("missing package version")?;
            ensure!(
                checksum.len() == 64
                    && checksum
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')),
                "invalid Cargo.lock checksum for {name} {version}"
            );
            if let Some(previous) = checksums.insert((name, version), checksum) {
                ensure!(
                    previous == checksum,
                    "conflicting Cargo.lock checksums for {name} {version}"
                );
            }
        }
    }
    for entry in bom["components"]
        .as_array_mut()
        .context("missing components")?
    {
        // Only a workspace crate has properties, and no checksum.
        if entry.get("properties").is_some() {
            continue;
        }
        let key = (str_field(entry, "name")?, str_field(entry, "version")?);
        let checksum = *checksums
            .get(&key)
            .with_context(|| format!("Cargo.lock has no checksum for {}", entry["bom-ref"]))?;
        entry["hashes"] = json!([{"alg":"SHA-256","content":checksum}]);
    }
    serial(bom)
}

pub fn vsix(server: &Value, lock: &Value, version: &str, platform: &str) -> Result<Value> {
    let subject = format!("vlie-vscode-{platform}");
    let server_ref = str_field(&server["metadata"]["component"], "bom-ref")?;
    let server_version = str_field(&server["metadata"]["component"], "version")?;
    ensure!(
        server_version == version,
        "the server inventory describes version {server_version}, not {version}"
    );
    let mut components =
        vec![json!({"type":"application","bom-ref":server_ref,"name":"vlie","version":version})];
    components.extend(array(&server["components"])?.iter().cloned());
    let mut refs = vec![server_ref.to_owned()];
    for (path, pkg) in lock["packages"]
        .as_object()
        .context("missing npm packages")?
    {
        if path.is_empty()
            || ["dev", "devOptional", "optional"]
                .iter()
                .any(|key| pkg[*key] == true)
        {
            continue;
        }
        let name = path.rsplit("node_modules/").next().unwrap_or(path);
        let mut entry = component(
            "npm",
            name,
            str_field(pkg, "version")?,
            pkg["license"].as_str(),
        );
        let encoded = pkg["integrity"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha512-"))
            .with_context(|| format!("the npm lockfile has no SHA-512 digest for {name}"))?;
        let digest = STANDARD.decode(encoded)?;
        ensure!(digest.len() == 64, "invalid SHA-512 digest for {name}");
        let mut hex = String::new();
        for byte in digest {
            write!(hex, "{byte:02x}")?;
        }
        entry["hashes"] = json!([{"alg":"SHA-512","content":hex}]);
        refs.push(str_field(&entry, "bom-ref")?.to_owned());
        components.push(entry);
    }
    refs.sort();
    refs.dedup();
    let mut dependencies = array(&server["dependencies"])?.clone();
    dependencies.push(json!({"ref":purl("generic",&subject,version),"dependsOn":refs}));
    document(&subject, version, components, dependencies)
}
