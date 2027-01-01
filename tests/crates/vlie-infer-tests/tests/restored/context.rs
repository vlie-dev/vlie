// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Restored tests from `origin/main:crates/vlie-infer/src/context.rs`.

    use std::collections::BTreeMap;
    use std::path::Path;
    use std::sync::Arc;

    use vlie_def::{ClassViewKey, declared_nested_type_id_in, resolve_type_id_in_view};
    use vlie_salsa::{
        ClasspathInput, Compilation, CompilationId, FileCompilations, Language, TestDb,
    };
    use vlie_types::{Nullability, Type, TypeArg, TypeKind};

    use crate::infer_compat::context::{
        enclosing_class_type_param, rename_owner_type_params, substitute_owner_type_params,
    };

    #[test]
    fn declaration_renaming_preserves_occurrence_nullability() {
        let db = TestDb::new();
        let db = db.db();
        let owner = |name| {
            vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Source(vlie_core::FileId::new(1)),
                vlie_salsa::FqName::from_segments("test", &[name]),
            )
        };
        let from = owner("From");
        let to = owner("To");
        let param = |owner, nullability| {
            Type::new(db, TypeKind::TypeParam { owner, index: 0 }, nullability)
        };
        let signature = |owner| {
            Type::new(
                db,
                TypeKind::Function {
                    receiver: None,
                    params: Box::new([
                        param(owner, Nullability::Unknown),
                        param(owner, Nullability::Nullable),
                        param(owner, Nullability::NotNull),
                    ]),
                    ret: Type::new(
                        db,
                        TypeKind::Array(param(owner, Nullability::Unknown)),
                        Nullability::Unknown,
                    ),
                    suspend: false,
                },
                Nullability::NotNull,
            )
        };
        assert_eq!(
            rename_owner_type_params(db, from, to, 1, signature(from), None),
            signature(to)
        );
        assert_eq!(
            rename_owner_type_params(db, from, to, 0, signature(from), None),
            signature(from)
        );
        assert_eq!(
            substitute_owner_type_params(
                db,
                from,
                param(from, Nullability::Unknown),
                &[param(to, Nullability::NotNull)],
                None,
            ),
            param(to, Nullability::Unknown)
        );
    }

    /// Sixty-four pairs, each of the one before it twice, hold a variable at
    /// 2^64 paths. A walk visits each distinct part once.
    #[test]
    fn a_type_of_shared_parts_is_substituted_once_per_part() {
        let db = TestDb::new();
        let db = db.db();
        let id = |name| {
            vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Source(vlie_core::FileId::new(1)),
                vlie_salsa::FqName::from_segments("test", &[name]),
            )
        };
        let (from, to, pair) = (id("From"), id("To"), id("Pair"));
        let pairs = |owner| {
            let variable = Type::new(
                db,
                TypeKind::TypeParam { owner, index: 0 },
                Nullability::NotNull,
            );
            (0..64).fold(variable, |part, _| {
                Type::new(
                    db,
                    TypeKind::Applied {
                        base: pair,
                        args: Box::new([TypeArg::Invariant(part), TypeArg::Covariant(part)]),
                        outer: None,
                    },
                    Nullability::NotNull,
                )
            })
        };
        let renamed = rename_owner_type_params(db, from, to, 1, pairs(from), None);
        assert!(renamed == pairs(to));
    }

    fn utf8_cp(s: &str) -> Vec<u8> {
        let mut e = vec![1u8];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    }

    fn outer_class_bytes(internal_name: &str, signature: &str) -> Vec<u8> {
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 7];
        out.extend(utf8_cp(internal_name)); // #1
        out.extend([7, 0, 1]); // #2 Class
        out.extend(utf8_cp("java/lang/Object")); // #3
        out.extend([7, 0, 3]); // #4 Class
        out.extend(utf8_cp("Signature")); // #5
        out.extend(utf8_cp(signature)); // #6
        out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 1]);
        out.extend([0, 5, 0, 0, 0, 2, 0, 6]);
        out
    }

    fn inner_class_bytes(inner_internal: &str, outer_internal: &str, simple: &str) -> Vec<u8> {
        let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 9];
        out.extend(utf8_cp(inner_internal)); // #1
        out.extend([7, 0, 1]); // #2
        out.extend(utf8_cp("java/lang/Object")); // #3
        out.extend([7, 0, 3]); // #4
        out.extend(utf8_cp(outer_internal)); // #5
        out.extend([7, 0, 5]); // #6
        out.extend(utf8_cp(simple)); // #7
        out.extend(utf8_cp("InnerClasses")); // #8
        out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 1]);
        out.extend([0, 8, 0, 0, 0, 10, 0, 1, 0, 2, 0, 6, 0, 7, 0, 1]);
        out
    }

    fn write_class_dir(
        root: &Path,
        name: &str,
        classes: &[(&str, &[u8])],
        tag: u8,
    ) -> vlie_salsa::JarEntry {
        let dir = root.join(name);
        for (internal, bytes) in classes {
            let path = dir.join(format!("{internal}.class"));
            std::fs::create_dir_all(path.parent().expect("class file parent"))
                .expect("create class dir");
            std::fs::write(path, bytes).expect("write class file");
        }
        vlie_salsa::JarEntry::new(dir, [tag; 16])
    }

    #[test]
    fn enclosing_class_type_param_ignores_hidden_outer() {
        let dir = tempfile::tempdir().unwrap();
        let outer = outer_class_bytes("p/Outer", "<T:Ljava/lang/Object;>Ljava/lang/Object;");
        let inner = inner_class_bytes("p/Outer$Inner", "p/Outer", "Inner");

        let full_dir = write_class_dir(
            dir.path(),
            "full",
            &[("p/Outer", &outer), ("p/Outer$Inner", &inner)],
            1,
        );
        let orphan_dir = write_class_dir(dir.path(), "orphan", &[("p/Outer$Inner", &inner)], 2);

        let mut db = TestDb::new();
        let classpath =
            ClasspathInput::new(db.db(), Arc::from([full_dir.clone(), orphan_dir.clone()]));
        db.db_mut().set_classpath(classpath);
        let (_, full_file) = db.add_file_at("/w/full/Use.java", "class Use {}", Language::Java);
        let (_, orphan_file) = db.add_file_at("/w/orphan/Use.java", "class Use {}", Language::Java);
        db.seal_workspace();

        let id = |m: &str| CompilationId {
            module: m.into(),
            name: "main".into(),
        };
        let compilations = FileCompilations::new(
            db.db(),
            BTreeMap::from([(full_file, id("full")), (orphan_file, id("orphan"))]),
            BTreeMap::from([
                (
                    id("full"),
                    Compilation {
                        archives: Some(Arc::from([full_dir.path])),
                        ..Default::default()
                    },
                ),
                (
                    id("orphan"),
                    Compilation {
                        archives: Some(Arc::from([orphan_dir.path])),
                        ..Default::default()
                    },
                ),
            ]),
        );
        db.db_mut().set_file_compilations(compilations);

        let db = db.db();
        let full_view = ClassViewKey::of_file(db, full_file);
        let orphan_view = ClassViewKey::of_file(db, orphan_file);
        let outer_tid = resolve_type_id_in_view(db, full_view, "p", "Outer").unwrap();
        let inner_tid = declared_nested_type_id_in(db, full_view, outer_tid, "Inner").unwrap();

        assert_eq!(
            enclosing_class_type_param(db, full_view, inner_tid, "T", Nullability::NotNull),
            Some(Type::new(
                db,
                TypeKind::TypeParam {
                    owner: outer_tid,
                    index: 0,
                },
                Nullability::NotNull,
            ))
        );
        assert_eq!(
            enclosing_class_type_param(db, orphan_view, inner_tid, "T", Nullability::NotNull),
            None
        );
    }

    #[test]
    fn resolve_signature_type_ref_keeps_class_header_scope_separate_from_member_scope() {
        let (mut db, sf) = TestDb::single_java(
            "package p;\ninterface Node {}\nclass Graph<N extends Node> { static class Node {} }",
        );
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, sf.file_id(db));
        let fim = vlie_resolve::file_import_map(db, sf);
        let outer_node_tid = resolve_type_id_in_view(db, view, "p", "Node").expect("p.Node");
        let graph_tid = resolve_type_id_in_view(db, view, "p", "Graph").expect("p.Graph");
        let nested_node_tid =
            declared_nested_type_id_in(db, view, graph_tid, "Node").expect("p.Graph.Node");
        let node_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("Node"));

        // Class-header scope (`own = Graph`, `enclosing = None`, JLS 6.3): must
        // resolve outer `p.Node`, NOT `p.Graph.Node`.
        let header_resolved = crate::infer_compat::context::resolve_type_ref_with_type_params(
            db,
            &fim,
            &node_ref,
            &[("N", 0)],
            graph_tid,
            None,
        );
        assert!(
            matches!(header_resolved.kind(db), TypeKind::Applied { base, .. } if *base == outer_node_tid),
            "expected outer p.Node in class header, got {header_resolved:?}"
        );

        // Member scope (`enclosing = Some(Graph)`): sees `p.Graph.Node`.
        let method_tp_owner = vlie_salsa::TypeId::new(
            db,
            vlie_salsa::DeclOrigin::MethodTypeParams {
                file: sf.file_id(db),
                top_level: 1,
                nesting: Box::new([]),
                member_index: 0,
            },
            vlie_salsa::FqName::from_segments("p", &["Graph", "m"]),
        );
        let member_resolved = crate::infer_compat::context::resolve_type_ref_with_type_params(
            db,
            &fim,
            &node_ref,
            &[("M", 0)],
            method_tp_owner,
            Some((&[("N", 0)], graph_tid)),
        );
        assert!(
            matches!(member_resolved.kind(db), TypeKind::Applied { base, .. } if *base == nested_node_tid),
            "expected p.Graph.Node in member scope, got {member_resolved:?}"
        );

        // Synthetic `DeclOrigin::Error` owner (such as `<ctor-subst>`): must
        // fall back to `enclosing` class scope for outer type parameters.
        let (mut kdb, ksf) =
            TestDb::single_kotlin("package p\nclass Outer<E> { inner class Inner<T>(val x: E) }");
        kdb.seal_workspace();
        let kdb = kdb.db();
        let kview = ClassViewKey::of_file(kdb, ksf.file_id(kdb));
        let kfim = vlie_resolve::file_import_map(kdb, ksf);
        let outer_tid = resolve_type_id_in_view(kdb, kview, "p", "Outer").expect("p.Outer");
        let inner_tid =
            declared_nested_type_id_in(kdb, kview, outer_tid, "Inner").expect("p.Outer.Inner");
        let ctor_owner = vlie_salsa::TypeId::new(
            kdb,
            vlie_salsa::DeclOrigin::Error,
            vlie_salsa::FqName::from_segments("p", &["Outer", "Inner", "<ctor-subst>"]),
        );
        let e_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("E"));
        let e_resolved = crate::infer_compat::context::resolve_type_ref_with_type_params(
            kdb,
            &kfim,
            &e_ref,
            &[("T", 0)],
            ctor_owner,
            Some((&[], inner_tid)),
        );
        assert!(
            matches!(e_resolved.kind(kdb), TypeKind::TypeParam { owner, index: 0, .. } if *owner == outer_tid),
            "expected Outer.E via enclosing inner class scope, got {e_resolved:?}"
        );

        let missing_ref = vlie_def::TypeRef::named([], vlie_def::Name::new("MissingNested"));
        let unresolved = crate::infer_compat::context::resolve_type_ref_with_type_params(
            db,
            &fim,
            &missing_ref,
            &[("M", 0)],
            method_tp_owner,
            None,
        );
        assert!(
            matches!(unresolved.kind(db), TypeKind::Error),
            "MethodTypeParams owner must not act as lexical class scope: {unresolved:?}"
        );
    }

    #[test]
    fn wildcard_resolves_real_java_lang_object_when_present() {
        let mut db = TestDb::new();
        let _ = db.add_java("package java.lang;\npublic class Object {}");
        let (use_sf, use_file) = db.add_java("class Use {}");
        db.seal_workspace();
        let db = db.db();
        let view = ClassViewKey::of_file(db, use_file);
        let fim = vlie_resolve::file_import_map(db, use_sf);
        let real_object = resolve_type_id_in_view(db, view, "java.lang", "Object")
            .expect("workspace java.lang.Object");
        let use_tid = resolve_type_id_in_view(db, view, "", "Use").expect("Use");
        let wildcard = vlie_def::TypeRef::Wildcard { bound: None };

        for resolved in [
            crate::infer_compat::context::resolve_type_ref_impl(db, &fim, &wildcard),
            crate::infer_compat::context::resolve_type_ref_with_owner(db, &fim, &wildcard, Some(use_tid)),
            crate::infer_compat::context::resolve_type_ref_with_type_params(db, &fim, &wildcard, &[], use_tid, None),
        ] {
            assert!(
                matches!(resolved.kind(db), TypeKind::Applied { base, .. } if *base == real_object),
                "expected real java.lang.Object, got {resolved:?}"
            );
        }
    }

    #[test]
    fn map_owner_type_params_survives_deep_nesting() {
        let db = TestDb::new();
        let db = db.db();
        let owner = |name| {
            vlie_salsa::TypeId::new(
                db,
                vlie_salsa::DeclOrigin::Source(vlie_core::FileId::new(1)),
                vlie_salsa::FqName::from_segments("test", &[name]),
            )
        };
        let from = owner("From");
        let to = owner("To");
        let leaf = Type::new(
            db,
            TypeKind::TypeParam {
                owner: from,
                index: 0,
            },
            Nullability::NotNull,
        );
        let mut deep = leaf;
        for _ in 0..200 {
            deep = Type::new(db, TypeKind::Array(deep), Nullability::NotNull);
        }
        let int_ty = Type::new_primitive(db, vlie_types::PrimitiveType::Int);
        fn innermost<'db>(db: &'db dyn vlie_salsa::Db, mut ty: Type<'db>) -> Type<'db> {
            while let TypeKind::Array(elem) = ty.kind(db) {
                ty = *elem;
            }
            ty
        }
        let substituted = substitute_owner_type_params(db, from, deep, &[int_ty], None);
        assert!(matches!(substituted.kind(db), TypeKind::Array(_)));
        assert!(
            !substituted.has_type_param(db),
            "deep substitution must not leak a foreign type parameter"
        );
        assert_eq!(innermost(db, substituted), int_ty);

        let renamed = rename_owner_type_params(db, from, to, 1, deep, None);
        assert!(matches!(renamed.kind(db), TypeKind::Array(_)));
        assert!(
            !renamed.mentions_type_param_of(db, from),
            "deep renaming must not leak a foreign type parameter"
        );
        assert!(matches!(
            innermost(db, renamed).kind(db),
            TypeKind::TypeParam { owner, index: 0 } if *owner == to
        ));
    }
