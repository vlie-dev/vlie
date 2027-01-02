// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use smol_str::SmolStr;
use tempfile::TempDir;
use vlie_binary_archives::jimage::MAGIC;
use vlie_binary_declarations::class_stub::ClassStub;
use vlie_library_index::disk_cache::{
    default_cache_dir, invalidate_stale_cache, open_library_store, open_stub_cache,
    open_stub_cache_at, read_class_stub_from_cache, read_jdk_module_descriptors, record_archives,
    write_class_stubs_to_cache, write_jdk_module_descriptors,
};
use vlie_library_index::jdk_modules::{
    DescriptorMemo, DescriptorSource, jdk_module_archive_for_platform,
    jdk_module_archive_for_release, jdk_modules_fingerprint, load_jdk_module_descriptors,
};
use vlie_library_index::queries::lookup_class_stub;
use vlie_library_index::stub_memo::stub_memo;
use vlie_library_index::timing::{
    in_background, is_background, measure_decode, stub_decode_elapsed,
};
use vlie_library_index::{drain_stub_cache, jdk_proprietary_packages};
use vlie_salsa::{ClasspathInput, InternedPath, JarEntry, PlatformArchive, VlieDatabase};

use super::library_query_cache_identity::{jar_of_classes, minimal_class};

/// Build a valid class file with a single public static method whose name is
/// `method_name` so distinct JAR versions produce distinct decoded `ClassStub`s.
fn class_with_method(internal_name: &str, method_name: &str) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 7];
    out.extend(utf8(internal_name));
    out.extend([7, 0, 1]);
    out.extend(utf8("java/lang/Object"));
    out.extend([7, 0, 3]);
    out.extend(utf8(method_name));
    out.extend(utf8("()V"));
    out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
    out.extend([0, 0x09, 0, 5, 0, 6, 0, 0]);
    out.extend([0, 0]);
    out
}

/// Build a synthetic `com/sun/tools/javac/resources/ct.class` whose
/// `getContents()[[Ljava/lang/Object;` bytecode loads `pairs` of string
/// constants via `ldc` (opcode 0x12).
fn ct_bundle_class(pairs: &[(&str, &str)]) -> Vec<u8> {
    let utf8 = |s: &str| {
        let mut e = vec![1];
        e.extend((s.len() as u16).to_be_bytes());
        e.extend(s.as_bytes());
        e
    };
    let mut cp = Vec::new();
    cp.extend(utf8("com/sun/tools/javac/resources/ct"));
    cp.extend([7, 0, 1]);
    cp.extend(utf8("java/lang/Object"));
    cp.extend([7, 0, 3]);
    cp.extend(utf8("getContents"));
    cp.extend(utf8("()[[Ljava/lang/Object;"));
    cp.extend(utf8("Code"));
    let mut next_cp: u16 = 8;

    let mut code = Vec::new();
    for &(k, v) in pairs {
        for text in [k, v] {
            let utf8_idx = next_cp;
            cp.extend(utf8(text));
            next_cp += 1;
            let str_idx = next_cp;
            cp.push(8); // CONSTANT_String
            cp.extend(utf8_idx.to_be_bytes());
            next_cp += 1;
            assert!(str_idx <= 255, "fixture expects ldc single-byte index");
            code.push(0x12); // ldc
            code.push(str_idx as u8);
        }
    }
    code.push(0xB0); // areturn

    let mut out = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
    out.extend(next_cp.to_be_bytes());
    out.extend(cp);
    out.extend([0, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 1]);
    out.extend([0, 0x01, 0, 5, 0, 6, 0, 1]);
    out.extend([0, 7]);
    let attr_len = (12 + code.len()) as u32;
    out.extend(attr_len.to_be_bytes());
    out.extend(2u16.to_be_bytes());
    out.extend(1u16.to_be_bytes());
    out.extend((code.len() as u32).to_be_bytes());
    out.extend(&code);
    out.extend(0u16.to_be_bytes());
    out.extend(0u16.to_be_bytes());
    out.extend([0, 0]);
    out
}

/// Build a single-entry synthetic jimage (1-slot redirect table pointing to
/// slot 0) so `JImage::read("/<module>/<parent>/<base>.<ext>")` succeeds.
fn build_single_entry_jimage(
    module: &str,
    parent: &str,
    base: &str,
    ext: &str,
    payload: &[u8],
) -> Vec<u8> {
    let mut strings = vec![0u8];
    let mut add_str = |s: &str| -> u32 {
        if s.is_empty() {
            return 0;
        }
        let off = strings.len() as u32;
        strings.extend_from_slice(s.as_bytes());
        strings.push(0);
        off
    };
    let mut locations = vec![0u8];
    let write_attr = |buf: &mut Vec<u8>, kind: u8, val: u64| {
        if val == 0 {
            return;
        }
        let bytes = val.to_be_bytes();
        let first_nz = bytes.iter().position(|&b| b != 0).unwrap_or(7);
        let len = 8 - first_nz;
        buf.push((kind << 3) | ((len - 1) as u8));
        buf.extend_from_slice(&bytes[first_nz..]);
    };

    let loc_off = locations.len() as u32;
    let m_off = add_str(module);
    let p_off = add_str(parent);
    let b_off = add_str(base);
    let e_off = add_str(ext);
    write_attr(&mut locations, 1, u64::from(m_off));
    write_attr(&mut locations, 2, u64::from(p_off));
    write_attr(&mut locations, 3, u64::from(b_off));
    write_attr(&mut locations, 4, u64::from(e_off));
    write_attr(&mut locations, 7, payload.len() as u64);
    locations.push(0);

    let version: u32 = 1 << 16;
    let mut out = Vec::new();
    for word in [
        MAGIC,
        version,
        0u32,
        1u32, // resource_count
        1u32, // table_len
        locations.len() as u32,
        strings.len() as u32,
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&(-1i32).to_le_bytes());
    out.extend_from_slice(&loc_off.to_le_bytes());
    out.extend_from_slice(&locations);
    out.extend_from_slice(&strings);
    out.extend_from_slice(payload);
    out
}

/// Replacing a JAR at the exact same path and updating its classpath hash
/// produces a new stub in both the in-memory memo and the persistent disk
/// cache, retiring the old hash's cached stub.
#[test]
fn changed_jar_under_same_path_produces_new_stub_on_disk_and_in_memo() {
    let _lease = open_stub_cache().expect("isolated shared stub cache opens");
    let cache_dir = default_cache_dir(None);
    let tmp = TempDir::new().unwrap();
    let class_path = "evolving/Api.class";

    let v1_bytes = class_with_method("evolving/Api", "versionOne");
    let (jar_path, hash_v1) = jar_of_classes(tmp.path(), &[(class_path, &v1_bytes)]);
    let entry_v1 = JarEntry::new(jar_path.clone(), hash_v1);
    record_archives(&cache_dir, std::slice::from_ref(&entry_v1)).unwrap();

    let db1 = VlieDatabase::new();
    let jar_v1 = entry_v1.jar_id(&db1);
    let interned = InternedPath::new(&db1, SmolStr::from(class_path));
    let stub_v1 = lookup_class_stub(&db1, jar_v1, interned).expect("v1 stub decodes");
    assert!(stub_v1.members.iter().any(|m| m.name == "versionOne"));
    drain_stub_cache();

    assert_eq!(
        stub_memo()
            .get(hash_v1, class_path)
            .map(|d| d.stub.members[0].name.clone()),
        Some(SmolStr::from("versionOne"))
    );
    assert_eq!(
        read_class_stub_from_cache(hash_v1, class_path, &cache_dir)
            .unwrap()
            .as_ref(),
        Some(&*stub_v1)
    );

    // Overwrite the JAR at the exact same path with a new method signature.
    let v2_bytes = class_with_method("evolving/Api", "versionTwo");
    let (jar_path_v2, hash_v2) = jar_of_classes(tmp.path(), &[(class_path, &v2_bytes)]);
    assert_eq!(jar_path_v2, jar_path);
    assert_ne!(hash_v1, hash_v2);
    let entry_v2 = JarEntry::new(jar_path, hash_v2);
    record_archives(&cache_dir, std::slice::from_ref(&entry_v2)).unwrap();

    let db2 = VlieDatabase::new();
    let jar_v2 = entry_v2.jar_id(&db2);
    let interned_v2 = InternedPath::new(&db2, SmolStr::from(class_path));
    let stub_v2 = lookup_class_stub(&db2, jar_v2, interned_v2).expect("v2 stub decodes");
    assert!(stub_v2.members.iter().any(|m| m.name == "versionTwo"));
    assert!(!stub_v2.members.iter().any(|m| m.name == "versionOne"));
    drain_stub_cache();

    // New stub is in both the in-memory memo and disk cache; old disk stub is retired.
    let memo_v2 = stub_memo()
        .get(hash_v2, class_path)
        .expect("v2 stub in memo");
    assert!(Arc::ptr_eq(&memo_v2.stub, &stub_v2));
    assert_eq!(
        read_class_stub_from_cache(hash_v2, class_path, &cache_dir)
            .unwrap()
            .as_ref(),
        Some(&*stub_v2)
    );
    assert!(
        read_class_stub_from_cache(hash_v1, class_path, &cache_dir)
            .unwrap()
            .is_none(),
        "replaced archive's old stub must be retired on disk"
    );
}

#[test]
fn invalidate_stale_cache_preserves_jdk_module_descriptors() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path();
    let _lease = open_library_store(dir).unwrap();

    let kept = [11u8; 16];
    let dropped = [22u8; 16];
    write_class_stubs_to_cache(
        &[
            (kept, "p/Kept.class", &ClassStub::new("p.Kept".into())),
            (
                dropped,
                "p/Dropped.class",
                &ClassStub::new("p.Dropped".into()),
            ),
        ],
        dir,
    )
    .unwrap();
    let descriptor = vlie_binary_archives::module_descriptor_from_class_bytes(include_bytes!(
        "../fixtures/modules/api/module-info.class"
    ))
    .unwrap();
    write_jdk_module_descriptors(0x1234_5678, std::slice::from_ref(&descriptor), dir).unwrap();

    invalidate_stale_cache(dir, &[kept]).unwrap();

    assert!(
        read_class_stub_from_cache(kept, "p/Kept.class", dir)
            .unwrap()
            .is_some()
    );
    assert!(
        read_class_stub_from_cache(dropped, "p/Dropped.class", dir)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        read_jdk_module_descriptors(0x1234_5678, dir),
        Some(vec![descriptor]),
        "invalidate_stale_cache must not evict jdk_modules:* entries from DeclIndex"
    );

    // Non-existent cache directory is a no-op.
    invalidate_stale_cache(&dir.join("missing"), &[kept]).unwrap();
}

#[test]
fn proprietary_packages_decode_from_synthetic_runtime_image() {
    let tmp = TempDir::new().unwrap();

    // 1. No classpath set -> empty.
    let db_empty = VlieDatabase::new();
    assert!(jdk_proprietary_packages(&db_empty).is_empty());

    // 2. Classpath with no `modules` runtime image -> empty.
    let mut db_no_image = VlieDatabase::new();
    let (jar_path, jar_hash) = jar_of_classes(tmp.path(), &[]);
    let cp_jar = ClasspathInput::new(&db_no_image, vec![JarEntry::new(jar_path, jar_hash)].into());
    db_no_image.set_classpath(cp_jar);
    assert!(jdk_proprietary_packages(&db_no_image).is_empty());

    // 3. Synthetic `lib/modules` holding `ct.class` with proprietary and public pairs.
    let lib_dir = tmp.path().join("lib");
    std::fs::create_dir_all(&lib_dir).unwrap();
    let image_path = lib_dir.join("modules");
    let ct_bytes = ct_bundle_class(&[
        ("sun.misc.*", "proprietary compact1"),
        ("java.lang.*", "compact1"),
        ("com.sun.security.auth.*", "proprietary"),
        ("not.a.wildcard", "proprietary"),
    ]);
    let jimage_bytes = build_single_entry_jimage(
        "jdk.compiler",
        "com/sun/tools/javac/resources",
        "ct",
        "class",
        &ct_bytes,
    );
    std::fs::write(&image_path, &jimage_bytes).unwrap();
    let image_hash = *vlie_runtime::hash_classpath_entry_cached(&image_path)
        .unwrap()
        .as_bytes();

    let mut db = VlieDatabase::new();
    let cp = ClasspathInput::new(&db, vec![JarEntry::new(image_path, image_hash)].into());
    db.set_classpath(cp);
    let pkgs = jdk_proprietary_packages(&db);
    assert!(pkgs.contains("sun.misc"), "pkgs={pkgs:?}");
    assert!(pkgs.contains("com.sun.security.auth"), "pkgs={pkgs:?}");
    assert!(!pkgs.contains("java.lang"), "pkgs={pkgs:?}");
    assert!(!pkgs.contains("not.a.wildcard"), "pkgs={pkgs:?}");

    // 4. Runtime image without `ct.class` -> empty.
    let empty_img_dir = tmp.path().join("empty_lib");
    std::fs::create_dir_all(&empty_img_dir).unwrap();
    let empty_img = empty_img_dir.join("modules");
    std::fs::write(
        &empty_img,
        build_single_entry_jimage(
            "java.base",
            "java/lang",
            "Object",
            "class",
            &minimal_class("java/lang/Object"),
        ),
    )
    .unwrap();
    let empty_hash = *vlie_runtime::hash_classpath_entry_cached(&empty_img)
        .unwrap()
        .as_bytes();
    let mut db_no_bundle = VlieDatabase::new();
    let cp2 = ClasspathInput::new(
        &db_no_bundle,
        vec![JarEntry::new(empty_img, empty_hash)].into(),
    );
    db_no_bundle.set_classpath(cp2);
    assert!(jdk_proprietary_packages(&db_no_bundle).is_empty());

    // 5. Corrupt `ct.class` bytes -> empty (not cached as valid).
    let bad_img_dir = tmp.path().join("bad_lib");
    std::fs::create_dir_all(&bad_img_dir).unwrap();
    let bad_img = bad_img_dir.join("modules");
    std::fs::write(
        &bad_img,
        build_single_entry_jimage(
            "jdk.compiler",
            "com/sun/tools/javac/resources",
            "ct",
            "class",
            b"not bytecode",
        ),
    )
    .unwrap();
    let bad_hash = *vlie_runtime::hash_classpath_entry_cached(&bad_img)
        .unwrap()
        .as_bytes();
    let mut db_bad = VlieDatabase::new();
    let cp3 = ClasspathInput::new(&db_bad, vec![JarEntry::new(bad_img, bad_hash)].into());
    db_bad.set_classpath(cp3);
    assert!(jdk_proprietary_packages(&db_bad).is_empty());
}

#[test]
fn measure_decode_charges_foreground_and_skips_background() {
    assert!(!is_background());
    let before = stub_decode_elapsed();
    let out = measure_decode(|| {
        std::thread::sleep(Duration::from_millis(5));
        42u32
    });
    assert_eq!(out, 42);
    let after_fg = stub_decode_elapsed();
    assert!(
        after_fg > before,
        "foreground measure_decode must advance elapsed: before={before:?}, after={after_fg:?}"
    );

    let before_bg = stub_decode_elapsed();
    let bg_out = in_background(|| {
        assert!(is_background());
        measure_decode(|| {
            std::thread::sleep(Duration::from_millis(5));
            99u32
        })
    });
    assert_eq!(bg_out, 99);
    assert!(!is_background());
    assert_eq!(
        stub_decode_elapsed(),
        before_bg,
        "background measure_decode must not charge foreground decode elapsed time"
    );
}

#[test]
fn jdk_module_archive_resolution_handles_platform_and_release_overrides() {
    let tmp = TempDir::new().unwrap();
    let lib_dir = tmp.path().join("lib");
    std::fs::create_dir_all(&lib_dir).unwrap();
    let modules_path = lib_dir.join("modules");
    let ct_sym_path = lib_dir.join("ct.sym");
    let jar_path = tmp.path().join("plain.jar");

    // Create a minimal ct.sym with one release 17 module-info.sig matching `api`.
    let module_info = include_bytes!("../fixtures/modules/api/module-info.class");
    {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&ct_sym_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        zip.start_file("H/api/module-info.sig", opts).unwrap();
        zip.write_all(module_info).unwrap();
        zip.finish().unwrap();
    }
    std::fs::write(&modules_path, b"placeholder").unwrap();
    std::fs::write(&jar_path, b"placeholder").unwrap();

    let ct_hash = *vlie_runtime::hash_classpath_entry_cached(&ct_sym_path)
        .unwrap()
        .as_bytes();
    let mut db = VlieDatabase::new();
    let cp = ClasspathInput::new(
        &db,
        vec![
            JarEntry::new(jar_path.clone(), [1; 16]),
            JarEntry::new(modules_path.clone(), [2; 16]),
            JarEntry::at_release(ct_sym_path.clone(), ct_hash, 17),
        ]
        .into(),
    );
    db.set_classpath(cp);

    // 1. Non-JDK platform archive returns None.
    let plain_plat = PlatformArchive {
        path: jar_path,
        release: None,
    };
    assert!(jdk_module_archive_for_platform(&db, &plain_plat, Some(17)).is_none());

    // 2. Runtime image platform: release < 9 -> None; release None -> modules;
    //    release 17 -> sibling ct.sym at release 17; release 21 -> falls back to modules.
    let img_plat = PlatformArchive {
        path: modules_path.clone(),
        release: None,
    };
    assert!(jdk_module_archive_for_platform(&db, &img_plat, Some(8)).is_none());
    let default_id = jdk_module_archive_for_platform(&db, &img_plat, None).unwrap();
    assert_eq!(
        default_id.path(&db).as_str(),
        modules_path.to_string_lossy()
    );
    assert_eq!(default_id.release(&db), None);

    let rel17_id = jdk_module_archive_for_platform(&db, &img_plat, Some(17)).unwrap();
    assert_eq!(rel17_id.path(&db).as_str(), ct_sym_path.to_string_lossy());
    assert_eq!(rel17_id.release(&db), Some(17));

    let rel21_id = jdk_module_archive_for_platform(&db, &img_plat, Some(21)).unwrap();
    assert_eq!(rel21_id.path(&db).as_str(), modules_path.to_string_lossy());

    // 3. ct.sym platform: honors platform.release over override, rejects < 9 and None.
    let ct_plat_17 = PlatformArchive {
        path: ct_sym_path.clone(),
        release: Some(17),
    };
    let resolved_ct = jdk_module_archive_for_platform(&db, &ct_plat_17, Some(11)).unwrap();
    assert_eq!(resolved_ct.release(&db), Some(17));
    let ct_plat_none = PlatformArchive {
        path: ct_sym_path.clone(),
        release: None,
    };
    assert!(jdk_module_archive_for_platform(&db, &ct_plat_none, None).is_none());
    assert!(jdk_module_archive_for_platform(&db, &ct_plat_none, Some(8)).is_none());

    // 4. `jdk_module_archive_for_release`: <9 -> None, 17 -> ct.sym, None -> default.
    assert!(jdk_module_archive_for_release(&db, Some(8)).is_none());
    assert_eq!(
        jdk_module_archive_for_release(&db, Some(17))
            .unwrap()
            .path(&db)
            .as_str(),
        ct_sym_path.to_string_lossy()
    );
    assert!(jdk_module_archive_for_release(&db, None).is_some());

    // 5. Fingerprint changes with hash and release, and memo caches complete lists.
    let src_a = DescriptorSource {
        path: &ct_sym_path,
        hash: ct_hash,
        release: Some(17),
    };
    let src_b = DescriptorSource {
        path: &ct_sym_path,
        hash: [9; 16],
        release: Some(17),
    };
    let src_c = DescriptorSource {
        path: &ct_sym_path,
        hash: ct_hash,
        release: Some(21),
    };
    assert_ne!(
        jdk_modules_fingerprint(&src_a),
        jdk_modules_fingerprint(&src_b)
    );
    assert_ne!(
        jdk_modules_fingerprint(&src_a),
        jdk_modules_fingerprint(&src_c)
    );
    let cache_dir = tmp.path().join("cache");
    let _lease = open_stub_cache_at(&cache_dir).unwrap();
    let memo = DescriptorMemo::new(8);
    let loaded = load_jdk_module_descriptors(&src_a, &memo, &cache_dir);
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].name, "api");
}
