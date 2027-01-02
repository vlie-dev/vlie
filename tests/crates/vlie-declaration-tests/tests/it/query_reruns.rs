// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What an edit makes the readers of the extension queries and of the JVM
//! projection compute again: nothing for an edit in a body, and their own
//! answer for a changed input.

use std::sync::Arc;

use parking_lot::Mutex;
use vlie_declarations_kotlin::jvm_projection::jvm_projection;
use vlie_extension_abi as api;
use vlie_extension_declarations::extensions::{
    extension_config, extension_helpers, extension_local_types,
    extension_sneaky_throws_annotations, extension_stripped_elements, java_declarations,
};
use vlie_salsa::{Db, ExtensionConfigFile, ExtensionConfigFiles, Language, SourceFile, TestDb};

/// Each query's reader, which runs again only when the query's answer changed.
macro_rules! readers {
    ($($reader:ident reads $query:ident),* $(,)?) => {
        $(
            #[salsa::tracked(returns(copy))]
            fn $reader(db: &dyn Db, file: SourceFile) -> usize {
                format!("{:?}", $query(db, file)).len()
            }
        )*
    };
}

readers! {
    reads_declarations reads java_declarations,
    reads_config reads extension_config,
    reads_local_types reads extension_local_types,
    reads_helpers reads extension_helpers,
    reads_sneaky_throws reads extension_sneaky_throws_annotations,
    reads_stripped_elements reads extension_stripped_elements,
}

#[salsa::tracked(returns(copy))]
fn reads_projection(db: &dyn Db, file: SourceFile) -> usize {
    format!("{:?}", jvm_projection(db, file).tree).len()
}

const EXTENSION_READERS: [&str; 6] = [
    "reads_declarations",
    "reads_config",
    "reads_local_types",
    "reads_helpers",
    "reads_sneaky_throws",
    "reads_stripped_elements",
];

fn read_all(db: &dyn Db, file: SourceFile) {
    reads_declarations(db, file);
    reads_config(db, file);
    reads_local_types(db, file);
    reads_helpers(db, file);
    reads_sneaky_throws(db, file);
    reads_stripped_elements(db, file);
}

/// A host of one extension that runs on `@p.Gen` and adds the method `made`.
struct Host([api::ExtensionInfo; 1]);

impl Host {
    /// `name` is part of each answer the extension's description gives.
    fn new(name: &str) -> Arc<Self> {
        Arc::new(Self([api::ExtensionInfo {
            id: "gen".into(),
            content_hash: [u8::try_from(name.len()).expect("a short name"); 32],
            referenced_names: ["p.Gen".into()].into_iter().collect(),
            processor: None,
            annotations: vec!["p.Gen".into()],
            local_types: vec![(name.into(), api::LocalKind::Final)],
            helpers: vec![name.into()],
            stripped_elements: vec![name.into()],
            sneaky_throws_annotations: vec![name.into()],
            config_files: vec!["gen.config".into()],
            config_import: None,
        }]))
    }
}

impl api::ExtensionHost for Host {
    fn extensions(&self) -> &[api::ExtensionInfo] {
        &self.0
    }

    fn evaluate(
        &self,
        _id: &str,
        _class: &api::ClassDecl,
        _cancelled: &dyn Fn() -> bool,
    ) -> Result<api::PluginOutput, api::CallError> {
        Ok(api::PluginOutput {
            members: Vec::new(),
            facts: vec![api::Fact::Report {
                message: self.0[0].helpers[0].to_string(),
                cause: None,
                error: false,
                slot: None,
                annotation: Some("p.Gen".into()),
            }],
        })
    }
}

fn config(text: &str) -> Arc<[ExtensionConfigFile]> {
    Arc::from([ExtensionConfigFile {
        dir: "src".into(),
        name: "gen.config".into(),
        text: text.into(),
        imports: Box::new([]),
    }])
}

/// A database with its log of run queries.
struct Logged {
    db: TestDb,
    logs: Arc<Mutex<Option<Vec<String>>>>,
}

impl Logged {
    fn new() -> Self {
        let logs = Arc::new(Mutex::new(None));
        Self {
            db: TestDb::with_logs(logs.clone()),
            logs,
        }
    }

    /// The readers among `readers` that run during `read`.
    fn runs(&self, readers: &[&'static str], read: impl FnOnce(&dyn Db)) -> Vec<&'static str> {
        *self.logs.lock() = Some(Vec::new());
        read(self.db.db());
        let ran = self.logs.lock().take().unwrap();
        readers
            .iter()
            .copied()
            .filter(|reader| {
                ran.iter()
                    .any(|event| event.contains(&format!("{reader}(")))
            })
            .collect()
    }
}

#[test]
fn a_reader_of_the_extension_queries_runs_again_for_a_changed_input_alone() {
    let mut logged = Logged::new();
    let source = |member: &str, body: &str| {
        format!("package a;\n@p.Gen class A {{ void m() {{ {body} }} {member} }}\n")
    };
    let (file, _) = logged
        .db
        .add_file_at("src/A.java", &source("", ""), Language::Java);
    logged.db.db_mut().set_extension_host(
        Host::new("p.One"),
        Default::default(),
        Default::default(),
    );
    let input = ExtensionConfigFiles::new(logged.db.db(), "".into(), config("one"), Arc::from([]));
    logged.db.db_mut().set_extension_config_files(input);
    let runs = |logged: &Logged| logged.runs(&EXTENSION_READERS, |db| read_all(db, file));
    assert_eq!(runs(&logged), EXTENSION_READERS);

    logged.db.set_file_text(file, &source("", "int local = 1;"));
    assert_eq!(runs(&logged), [""; 0], "an edit in a body");

    logged.db.set_file_text(file, &source("int field;", ""));
    assert_eq!(runs(&logged), ["reads_declarations"], "a new member");

    salsa::Setter::to(input.set_files(logged.db.db_mut()), config("longer"));
    let after_config = runs(&logged);
    assert!(after_config.contains(&"reads_config"), "{after_config:?}");
    assert!(!after_config.contains(&"reads_helpers"), "{after_config:?}");

    logged.db.db_mut().set_extension_host(
        Host::new("p.Another"),
        Default::default(),
        Default::default(),
    );
    assert_eq!(
        runs(&logged),
        [
            "reads_declarations",
            "reads_local_types",
            "reads_helpers",
            "reads_sneaky_throws",
            "reads_stripped_elements",
        ],
        "another description of the extension"
    );
}

#[test]
fn a_reader_of_the_jvm_projection_runs_again_for_a_changed_declaration_alone() {
    let mut logged = Logged::new();
    let (file, _) = logged
        .db
        .add_kotlin("class C { fun m(): Int { return 1 } }\nfun top(): Int = 1\n");
    let runs = |logged: &Logged| {
        logged.runs(&["reads_projection"], |db| {
            reads_projection(db, file);
        })
    };
    assert_eq!(runs(&logged), ["reads_projection"]);

    for body in [
        "class C { fun m(): Int { return 22 } }\nfun top(): Int = 1\n",
        "class C { fun m(): Int { return 22 } }\nfun top(): Int = 1 + 2\n",
    ] {
        logged.db.set_file_text(file, body);
        assert_eq!(runs(&logged), [""; 0], "{body}");
    }

    logged.db.set_file_text(
        file,
        "class C { fun m(): Long { return 22 } }\nfun top(): Int = 1 + 2\n",
    );
    assert_eq!(runs(&logged), ["reads_projection"]);
}

#[test]
fn extension_readers_follow_enabling_and_disabling_the_host() {
    let mut logged = Logged::new();
    let (file, _) = logged.db.add_java("@p.Gen class A {}");
    let readers = [
        "reads_local_types",
        "reads_helpers",
        "reads_sneaky_throws",
        "reads_stripped_elements",
    ];
    let runs = |logged: &Logged| logged.runs(&readers, |db| read_all(db, file));
    assert_eq!(runs(&logged), readers);
    assert!(extension_helpers(logged.db.db(), file).is_empty());

    logged.db.db_mut().set_extension_host(
        Host::new("p.One"),
        Default::default(),
        Default::default(),
    );
    assert_eq!(runs(&logged), readers);
    assert_eq!(extension_helpers(logged.db.db(), file).as_ref(), ["p.One"]);
    assert_eq!(extension_local_types(logged.db.db(), file).len(), 1);
    assert_eq!(
        extension_sneaky_throws_annotations(logged.db.db(), file).len(),
        1
    );
    assert_eq!(extension_stripped_elements(logged.db.db(), file).len(), 1);

    logged.db.db_mut().set_extension_host(
        Arc::new(api::NoExtensions),
        Default::default(),
        Default::default(),
    );
    assert_eq!(runs(&logged), readers);
    assert!(extension_helpers(logged.db.db(), file).is_empty());
    assert!(extension_local_types(logged.db.db(), file).is_empty());
    assert!(extension_sneaky_throws_annotations(logged.db.db(), file).is_empty());
    assert!(extension_stripped_elements(logged.db.db(), file).is_empty());
    assert!(runs(&logged).is_empty());
}
