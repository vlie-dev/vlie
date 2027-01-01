// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Daemon engine, editor-attached sessions, transport, logging,
//! formatting, and public command tests.

#[cfg(test)]
use vlie_test_support as _;

pub mod editor;

/// A minimal class file with the specified class-file version.
/// The constant-pool padding ensures different versions have distinct bytes.
pub fn gate_class(major: u16) -> Vec<u8> {
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0];
    bytes.extend_from_slice(&major.to_be_bytes());
    bytes.extend_from_slice(&6u16.to_be_bytes());
    let padding = "v".repeat(usize::from(major));
    for (tag, value) in [
        (7u8, None),
        (1, Some("com/example/Gate")),
        (7, None),
        (1, Some("java/lang/Object")),
        (1, Some(padding.as_str())),
    ] {
        bytes.push(tag);
        match value {
            Some(text) => {
                bytes.extend_from_slice(&(text.len() as u16).to_be_bytes());
                bytes.extend_from_slice(text.as_bytes());
            }
            None => {
                let index: u16 = if bytes.len() < 20 { 2 } else { 4 };
                bytes.extend_from_slice(&index.to_be_bytes());
            }
        }
    }
    // public super, this #1, super #3, no interfaces, fields, methods
    // or attributes.
    for word in [0x0021u16, 1, 3, 0, 0, 0, 0] {
        bytes.extend_from_slice(&word.to_be_bytes());
    }
    bytes
}

/// A temporary Maven model referencing a class-file version and compiler JDK.
///
/// # Panics
/// Panics if the fixture directory or its files cannot be created.
pub fn gate_project(major: u16, toolchain: u16) -> tempfile::TempDir {
    let tmp = tempfile::TempDir::new().expect("temporary gate project");
    std::fs::create_dir_all(tmp.path().join("src/main/java/app"))
        .expect("create gate project source directory");
    std::fs::write(
        tmp.path().join("src/main/java/app/Use.java"),
        "package app;\nimport com.example.Gate;\nclass Use { Gate gate; }\n",
    )
    .expect("write gate project fixture");
    let classes = tmp.path().join("deps/classes");
    std::fs::create_dir_all(classes.join("com/example"))
        .expect("create gate project class directory");
    std::fs::write(classes.join("com/example/Gate.class"), gate_class(major))
        .expect("write gate class fixture");
    // A JDK home its build names, whose image Vlie needn't read: the
    // version its javac reads is the version of the JDK.
    let home = tmp.path().join(format!("jdk-{toolchain}"));
    std::fs::create_dir_all(&home).expect("write gate project fixture");
    std::fs::write(
        home.join("release"),
        format!("JAVA_VERSION=\"{toolchain}\"\n"),
    )
    .expect("write gate project fixture");
    let model = format!(
        r#"{{
  "version": 2,
  "build_system": "maven",
  "modules": [{{
"id": ":app",
"source_roots": [{{"path": "src/main/java", "kind": "source", "language": "java"}}],
"dependencies": [{{
  "id": "gate", "group": "g", "artifact": "gate", "version": "1",
  "path": "{}", "scope": "compile"
}}],
"compilations": [
  {{"name": "main", "source_roots": ["src/main/java"], "scopes": ["compile"],
    "java_source": 17, "java_home": "{}"}}
]
  }}]
}}"#,
        classes.display(),
        home.display()
    );
    std::fs::create_dir_all(tmp.path().join(".vlie")).expect("write gate project fixture");
    std::fs::write(tmp.path().join(".vlie/project.json"), model)
        .expect("write gate project fixture");
    tmp
}
