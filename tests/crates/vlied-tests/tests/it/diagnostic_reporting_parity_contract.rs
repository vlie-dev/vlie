// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_diagnostics::DiagnosticKind;

use vlied_check::{Session, diagnostics::*, load};

#[test]
fn cli_lsp_source_reporting_parity() {
    for count in [1, 2] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let write = |path: &str, text: &str| {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("pom.xml", "<project/>");
        write("src/p/Helper.java", "package p; public class Helper {}\n");
        write(
            "src/q/Written.java",
            "package q; import p.Helper; class Written {}\n",
        );
        write(
            "target/generated-sources/annotations/q/Emitted.java",
            "package q; import p.Helper; class Emitted {}\n",
        );
        write(
            "target/generated-sources/annotations/q/Broken.java",
            "package q; class Broken { int field = ; }\n",
        );
        write(
            ".vlie.toml",
            &format!(
                "[lint.rules]\n\"{}\" = \"warning\"\n",
                DiagnosticKind::UnusedImport.code()
            ),
        );
        let roots = ["src", "target/generated-sources/annotations"];
        let compilations: Vec<_> = (0..count)
            .map(|index| {
                serde_json::json!({
                    "name": format!("view{index}"),
                    "source_roots": roots,
                    "scopes": []
                })
            })
            .collect();
        write(
            ".vlie/project.json",
            &serde_json::json!({
                "version": 2, "build_system": "maven",
                "modules": [{"id": ":app", "path": ".", "source_roots": [
                    {"path": roots[0], "kind": "source", "language": "java"},
                    {"path": roots[1], "kind": "source", "language": "java", "generated": true}
                ], "compilations": compilations}]
            })
            .to_string(),
        );
        let (mut loaded, _) = load(root, None, Some(1), None, &mut |_| {}).unwrap();
        loaded
            .db
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let session = Session::from_loaded(loaded);
        let cli = session.diagnostics(session.files()).unwrap();
        let mut loaded = session.into_loaded();
        let db = &loaded.db;
        for path in [
            "src/q/Written.java",
            "target/generated-sources/annotations/q/Emitted.java",
            "target/generated-sources/annotations/q/Broken.java",
        ] {
            let id = loaded
                .files_indexed
                .iter()
                .copied()
                .find(|&id| loaded.vfs.file_path(id).ends_with(path))
                .unwrap();
            let ids = loaded.vfs.ids_of(loaded.vfs.file_of(id));
            assert_eq!(ids.len(), count);
            let views: Vec<_> = ids.iter().map(|&id| db.lookup_file(id).unwrap()).collect();
            let lsp = vlie_lsp::diagnostics::file_diagnostics(
                db,
                &views,
                Default::default(),
                &vlie_lsp::server::UriMapper::default(),
            );
            let mut cli: Vec<_> = cli
                .iter()
                .filter(|d| d.path.ends_with(path))
                .map(|d| (d.diagnostic.code(), format!("{:?}", d.severity)))
                .collect();
            let mut lsp: Vec<_> = lsp
                .sources
                .iter()
                .zip(&lsp.items)
                .map(|(d, item)| {
                    assert_eq!(
                        serde_json::to_value(&item.code).unwrap(),
                        serde_json::json!(d.code())
                    );
                    (d.code(), format!("{:?}", item.severity.unwrap()))
                })
                .collect();
            cli.sort();
            lsp.sort();
            assert_eq!(cli, lsp, "{count} views of {path}");
            assert_eq!(
                cli.iter().any(
                    |(code, severity)| *code == DiagnosticKind::UnusedImport.code()
                        && severity == "Warning"
                ),
                path.ends_with("Written.java")
            );
            if path.ends_with("Broken.java") {
                assert!(cli.iter().any(|(_, severity)| severity == "Error"));
            }
        }
        let cp = vlie_salsa::ClasspathInput::new(&loaded.db, Vec::new().into());
        loaded.db.set_classpath(cp);
        let cli = compilation_reports_with_class_files(
            &loaded.db,
            &loaded.project_root,
            [],
            Vec::new(),
            None,
            &loaded.working_set,
        );
        let lsp: Vec<_> = vlie_lsp_delivery::descriptors::descriptor_reports(
            &loaded.db,
            Default::default(),
            &Default::default(),
            &Default::default(),
        )
        .into_reports()
        .collect();
        let mut lsp: Vec<_> = lsp
            .iter()
            .flat_map(|(_, report)| report.sources.iter().zip(&report.items))
            .map(|(d, item)| (d.code(), format!("{:?}", item.severity.unwrap())))
            .collect();
        let mut cli: Vec<_> = cli
            .iter()
            .map(|d| (d.diagnostic.code(), format!("{:?}", d.severity)))
            .collect();
        cli.sort();
        lsp.sort();
        assert!(
            cli.iter()
                .any(|(code, _)| *code == DiagnosticKind::MissingPlatformLibrary.code())
        );
        assert_eq!(cli, lsp, "compilation reports with {count} views");
    }
}
