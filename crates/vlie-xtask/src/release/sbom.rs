// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! CycloneDX 1.5 inventories of the server and packaged extension.

use super::output;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use clap::{Args, Subcommand};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use regex::Regex;
use serde_json::{Value, json};
use sha1::{Digest, Sha1};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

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

#[derive(Args)]
pub(crate) struct SbomArgs {
    #[command(subcommand)]
    command: Inventory,
}

#[derive(Subcommand)]
enum Inventory {
    Server {
        #[arg(long)]
        target: String,
        #[arg(long)]
        version: String,
        #[arg(long)]
        out: PathBuf,
    },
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

pub(crate) fn run(args: SbomArgs) -> Result<()> {
    let root = crate::workspace::workspace_root()?;
    match args.command {
        Inventory::Server {
            target,
            version,
            out,
        } => write_server(&root, &target, &version, &out),
        Inventory::Vsix {
            server_sbom,
            package_lock,
            platform,
            version,
            out,
        } => {
            let server = read_json(&server_sbom)?;
            let lock = read_json(
                &package_lock.unwrap_or_else(|| root.join("editors/vscode/package-lock.json")),
            )?;
            write(&vsix(&server, &lock, &version, &platform)?, &out)
        }
    }
}

/// Writes the inventory of the server that `Cargo.lock` describes.
pub(super) fn write_server(root: &Path, target: &str, version: &str, out: &Path) -> Result<()> {
    let metadata: Value = serde_json::from_str(&output(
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
    let tree = output(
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
    lock_checksums(&mut bom, &fs::read_to_string(root.join("Cargo.lock"))?)?;
    write(&bom, out)
}

fn write(bom: &Value, out: &Path) -> Result<()> {
    fs::write(out, format!("{}\n", serde_json::to_string_pretty(bom)?))?;
    println!(
        "{}: {} components",
        out.display(),
        array(&bom["components"])?.len()
    );
    Ok(())
}

fn read_json(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

fn str_field<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .with_context(|| format!("missing {key}"))
}

fn array(value: &Value) -> Result<&Vec<Value>> {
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
        unique.insert(str_field(&entry, "bom-ref")?.to_owned(), entry);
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

fn parse_tree(text: &str) -> Result<BTreeSet<(String, String)>> {
    Ok(Regex::new(r"(?m)^(\S+) v(\S+)")?
        .captures_iter(text)
        .map(|m| (m[1].to_owned(), m[2].to_owned()))
        .collect())
}

fn server(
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
    let roots: Vec<_> = packages
        .iter()
        .filter(|(_, p)| matches!(p["name"].as_str(), Some("vlie" | "vlied")))
        .map(|(id, _)| *id)
        .collect();
    ensure!(
        roots.len() == 2,
        "the server inventory requires the vlie and vlied workspace packages"
    );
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

fn lock_checksums(bom: &mut Value, lock: &str) -> Result<()> {
    let lock: toml::Value = toml::from_str(lock)?;
    let entries = bom["components"]
        .as_array_mut()
        .context("missing components")?;
    for pkg in lock
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(checksum) = pkg.get("checksum").and_then(toml::Value::as_str) else {
            continue;
        };
        let name = pkg
            .get("name")
            .and_then(toml::Value::as_str)
            .context("missing package name")?;
        let version = pkg
            .get("version")
            .and_then(toml::Value::as_str)
            .context("missing package version")?;
        let reference = purl("cargo", name, version);
        for entry in entries.iter_mut().filter(|e| e["bom-ref"] == reference) {
            entry["hashes"] = json!([{"alg":"SHA-256","content":checksum}]);
        }
    }
    serial(bom)
}

fn vsix(server: &Value, lock: &Value, version: &str, platform: &str) -> Result<Value> {
    let subject = format!("vlie-vscode-{platform}");
    let server_ref = str_field(&server["metadata"]["component"], "bom-ref")?;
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
        if let Some(encoded) = pkg["integrity"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha512-"))
        {
            use std::fmt::Write as _;
            let mut hex = String::new();
            for byte in STANDARD.decode(encoded)? {
                write!(hex, "{byte:02x}")?;
            }
            entry["hashes"] = json!([{"alg":"SHA-512","content":hex}]);
        }
        refs.push(str_field(&entry, "bom-ref")?.to_owned());
        components.push(entry);
    }
    refs.sort();
    let mut dependencies = array(&server["dependencies"])?.clone();
    dependencies.push(json!({"ref":purl("generic",&subject,version),"dependsOn":refs}));
    document(&subject, version, components, dependencies)
}

#[cfg(test)]
mod tests;
