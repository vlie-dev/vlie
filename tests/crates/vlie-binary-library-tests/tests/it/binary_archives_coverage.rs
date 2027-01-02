// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};

use smol_str::SmolStr;
use vlie_binary_archives::automatic_module::{
    automatic_module_name, exploded_module, identified_jar_module,
};
use vlie_binary_archives::jar::{
    JarClassIndex, JarReadError, JarReader, manifest_class_path, retag_unicode_extra_fields,
};
use vlie_binary_archives::jdk::{
    JdkError, JdkSource, archive_version_fingerprint, check_jdk_readable, jdk_at,
    jdk_boot_companion_jars, jimage_entries, list_jdk_entries, read_jdk_class,
};
use vlie_binary_archives::jimage::{JImage, JImageError, MAGIC, decode_location};
use vlie_binary_archives::klib::{CompositeArchive, is_klib_path, read_klib};
use vlie_binary_archives::module_descriptor::{
    decode_jdk_descriptors, module_descriptor_from_class_bytes,
};
use vlie_binary_archives::verified::{BlockDigests, VerifiedFile};
use vlie_binary_archives::{PlatformResolution, ProjectStructure};
use vlie_binary_declarations::class_stub::Deprecation;
use vlie_core::{ContentHash, KmpMetadataVisibility};

/// Build a minimal valid `.class` file for `internal_name`.
fn minimal_class_bytes(internal_name: &str) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // minor
    out.extend_from_slice(&65u16.to_be_bytes()); // major
    out.extend_from_slice(&5u16.to_be_bytes()); // cp count = 5 (slots 1..=4)
    // 1: Utf8 this
    out.push(1);
    out.extend_from_slice(&(internal_name.len() as u16).to_be_bytes());
    out.extend_from_slice(internal_name.as_bytes());
    // 2: Class -> 1
    out.extend_from_slice(&[7, 0, 1]);
    // 3: Utf8 java/lang/Object
    let obj = b"java/lang/Object";
    out.push(1);
    out.extend_from_slice(&(obj.len() as u16).to_be_bytes());
    out.extend_from_slice(obj);
    // 4: Class -> 3
    out.extend_from_slice(&[7, 0, 3]);
    // access, this=2, super=4, 0 ifaces, 0 fields, 0 methods, 0 attrs
    out.extend_from_slice(&[0x00, 0x21, 0, 2, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0]);
    out
}

/// `(module, parent, base, ext, flags, data)` entry descriptor for [`build_jimage`].
type JImageEntrySpec<'a> = (&'a str, &'a str, &'a str, &'a str, u8, &'a [u8]);

/// Build a synthetic jimage with the given `(module, parent, base, ext, flags, data)` entries.
fn build_jimage(
    version_major: u16,
    version_minor: u16,
    entries: &[JImageEntrySpec<'_>],
) -> Vec<u8> {
    let mut strings = vec![0u8]; // offset 0 = ""
    let mut add_str = |s: &str| -> u32 {
        if s.is_empty() {
            return 0;
        }
        let off = strings.len() as u32;
        strings.extend_from_slice(s.as_bytes());
        strings.push(0);
        off
    };

    let mut locations = vec![0u8]; // offset 0 is unused sentinel
    let mut offsets = Vec::new();
    let mut data = Vec::new();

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

    for &(module, parent, base, ext, flags, payload) in entries {
        let loc_off = locations.len() as u32;
        offsets.push(loc_off);
        let m_off = add_str(module);
        let p_off = add_str(parent);
        let b_off = add_str(base);
        let e_off = add_str(ext);
        let data_off = data.len() as u64;
        data.extend_from_slice(payload);

        write_attr(&mut locations, 1, u64::from(m_off));
        write_attr(&mut locations, 2, u64::from(p_off));
        write_attr(&mut locations, 3, u64::from(b_off));
        write_attr(&mut locations, 4, u64::from(e_off));
        write_attr(&mut locations, 5, data_off);
        write_attr(&mut locations, 7, payload.len() as u64);
        write_attr(&mut locations, 8, u64::from(flags));
        locations.push(0); // end of location
    }

    let table_len = offsets.len().max(1) as u32;
    let resource_count = entries.len() as u32;
    let version = (u32::from(version_major) << 16) | u32::from(version_minor);
    let mut out = Vec::new();
    for word in [
        MAGIC,
        version,
        0,
        resource_count,
        table_len,
        locations.len() as u32,
        strings.len() as u32,
    ] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    // redirect table (table_len * 4 zeros)
    out.resize(out.len() + (table_len as usize) * 4, 0);
    // offset table
    for &off in &offsets {
        out.extend_from_slice(&off.to_le_bytes());
    }
    if offsets.is_empty() {
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    out.extend_from_slice(&locations);
    out.extend_from_slice(&strings);
    out.extend_from_slice(&data);
    out
}

#[test]
fn jimage_rejects_truncated_headers_indexes_resources_and_directories() {
    let dir = tempfile::tempdir().unwrap();

    // 1. Directory path must surface `JImageError::Io` (not `NotAnImage`).
    assert!(matches!(JImage::open(dir.path()), Err(JImageError::Io(_))));

    // 2. Missing path surfaces `JImageError::Io`.
    assert!(matches!(
        JImage::open(&dir.path().join("missing")),
        Err(JImageError::Io(_))
    ));

    // 3. Header < 28 bytes and bad magic return `NotAnImage`.
    let short = dir.path().join("short");
    std::fs::write(&short, b"too short").unwrap();
    assert!(matches!(JImage::open(&short), Err(JImageError::NotAnImage)));

    let bad_magic = dir.path().join("bad_magic");
    std::fs::write(&bad_magic, [0x50, 0x4B, 0x03, 0x04].repeat(10)).unwrap();
    assert!(matches!(
        JImage::open(&bad_magic),
        Err(JImageError::NotAnImage)
    ));

    // 4. Unsupported minor version 1.2 -> `UnsupportedVersion { major: 1, minor: 2 }`.
    let v12 = dir.path().join("v12");
    std::fs::write(
        &v12,
        build_jimage(1, 2, &[("m", "", "A", "class", 0, b"x")]),
    )
    .unwrap();
    assert!(matches!(
        JImage::open(&v12),
        Err(JImageError::UnsupportedVersion { major: 1, minor: 2 })
    ));

    // 5. Truncated index (cut before end of strings/locations/tables) -> `Malformed`.
    let full = build_jimage(
        1,
        0,
        &[("java.base", "java/lang", "A", "class", 0, b"payload")],
    );
    for cut in [29, 32, full.len() - 10] {
        let p = dir.path().join(format!("trunc_idx_{cut}"));
        std::fs::write(&p, &full[..cut]).unwrap();
        assert!(
            matches!(JImage::open(&p), Err(JImageError::Malformed(_))),
            "cut at {cut} must fail as Malformed"
        );
    }

    // 6. Truncated resource payload (index complete, resource bytes truncated) -> `Malformed` on read.
    let trunc_res = dir.path().join("trunc_res");
    std::fs::write(&trunc_res, &full[..full.len() - 2]).unwrap();
    let img = JImage::open(&trunc_res).expect("index itself is intact");
    assert!(matches!(
        img.read("/java.base/java/lang/A.class"),
        Err(JImageError::Malformed(_))
    ));

    // 7. Empty resource (0 bytes) succeeds; preview flag 0x4 and `META-INF/preview` are excluded,
    // while `META-INF/preview2` is preserved.
    let rich = build_jimage(
        1,
        1,
        &[
            ("java.base", "java/lang", "Empty", "class", 0, b""),
            ("java.base", "java/lang", "PreviewFlag", "class", 0x4, b"x"),
            ("java.base", "META-INF/preview", "P", "class", 0, b"x"),
            ("java.base", "META-INF/preview2", "Keep", "class", 0, b"ok"),
        ],
    );
    let rich_path = dir.path().join("rich");
    std::fs::write(&rich_path, &rich).unwrap();
    let rich_img = JImage::open(&rich_path).expect("valid jimage 1.1");
    assert_eq!(
        rich_img.read("/java.base/java/lang/Empty.class").unwrap(),
        b""
    );
    assert!(matches!(
        rich_img.read("/java.base/java/lang/PreviewFlag.class"),
        Err(JImageError::NotFound(_))
    ));
    assert!(matches!(
        rich_img.read("/java.base/META-INF/preview/P.class"),
        Err(JImageError::NotFound(_))
    ));
    assert_eq!(
        rich_img
            .read("/java.base/META-INF/preview2/Keep.class")
            .unwrap(),
        b"ok"
    );

    // 8. `decode_location` error paths: OOB start, unterminated, invalid attribute kind >= 9.
    assert!(decode_location(&[0], 5).is_err());
    assert!(decode_location(&[8, 1], 0).is_err()); // missing terminating 0
    assert!(decode_location(&[9 << 3, 1, 0], 0).is_err()); // kind 9 out of range
}

#[test]
fn verified_file_and_block_digests_validate_ranges_reads_and_seeks() {
    // 1. `BlockDigests::capture` rejects inverted and out-of-bounds ranges, handles empty file.
    let mut empty = tempfile::tempfile().unwrap();
    let (empty_id, empty_digests) = BlockDigests::capture(&empty, 0, 0..0).unwrap();
    assert_eq!(empty_id, ContentHash::of_bytes(&[]));
    assert!(empty_digests.read(&empty, 0, &mut []).is_ok());
    assert!(empty_digests.read(&empty, 1, &mut []).is_err());
    let capture = |start, end| BlockDigests::capture(&empty, 0, start..end);
    assert!(capture(1, 0).is_err());
    assert!(capture(0, 1).is_err());

    // 2. Non-empty file with non-zero hashed start & unhashed footer.
    let data: Vec<u8> = (0u8..=255).cycle().take(128).collect();
    empty.write_all(&data).unwrap();
    let (sub_id, sub_digests) = BlockDigests::capture(&empty, 128, 32..96).unwrap();
    assert_eq!(sub_id, ContentHash::of_bytes(&data[32..96]));
    let mut buf = [0u8; 16];
    assert!(sub_digests.read(&empty, 16, &mut buf).is_err()); // before start
    assert!(sub_digests.read(&empty, 120, &mut buf).is_err()); // past file_len
    assert!(sub_digests.read(&empty, u64::MAX, &mut buf).is_err()); // overflow
    sub_digests.read(&empty, 96, &mut buf).unwrap(); // footer is block-verified too!
    assert_eq!(&buf, &data[96..112]);

    // 3. `VerifiedFile` capture, Seek (Start/Current/End/underflow), Read across plain+verified boundary & EOF.
    let mut zip_buf = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut zip_buf);
        w.start_file("a/A.class", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.write_all(b"hello world payload").unwrap();
        w.finish().unwrap();
    }
    let zip_bytes = zip_buf.into_inner();
    let dir = tempfile::tempdir().unwrap();
    let zip_path = dir.path().join("sample.jar");
    std::fs::write(&zip_path, &zip_bytes).unwrap();
    let (mut vf, hash, cd_start) = VerifiedFile::capture(File::open(&zip_path).unwrap()).unwrap();
    assert_eq!(hash, ContentHash::of_archive_bytes(&zip_bytes));
    assert!(cd_start.is_some());

    // Read full file spanning plain prefix + verified central directory, then EOF returns 0.
    let mut all = Vec::new();
    vf.read_to_end(&mut all).unwrap();
    assert_eq!(all, zip_bytes);
    assert_eq!(vf.read(&mut [0u8; 4]).unwrap(), 0);

    // Seek variants including negative underflow error.
    assert_eq!(vf.seek(SeekFrom::Start(4)).unwrap(), 4);
    assert_eq!(vf.seek(SeekFrom::Current(-2)).unwrap(), 2);
    assert!(vf.seek(SeekFrom::Current(-10)).is_err());
    assert_eq!(
        vf.seek(SeekFrom::End(-4)).unwrap(),
        (zip_bytes.len() - 4) as u64
    );
    assert!(
        vf.seek(SeekFrom::End(-(zip_bytes.len() as i64) - 1))
            .is_err()
    );
}

#[test]
fn jdk_rt_jar_boot_companions_and_jimage_entry_filtering() {
    let dir = tempfile::tempdir().unwrap();

    // 1. JDK 8 `jre/lib/rt.jar` + boot companions (`jce.jar`, `jsse.jar`, `charsets.jar`, `resources.jar`).
    let jdk8 = dir.path().join("jdk8");
    let jre_lib = jdk8.join("jre/lib");
    std::fs::create_dir_all(&jre_lib).unwrap();
    let rt_path = jre_lib.join("rt.jar");
    {
        let mut w = zip::ZipWriter::new(File::create(&rt_path).unwrap());
        w.start_file(
            "java/lang/Object.class",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        w.write_all(&minimal_class_bytes("java/lang/Object"))
            .unwrap();
        w.finish().unwrap();
    }
    for companion in ["jce.jar", "jsse.jar", "charsets.jar", "resources.jar"] {
        std::fs::write(jre_lib.join(companion), b"stub").unwrap();
    }

    let source = jdk_at(&jdk8);
    assert_eq!(
        source,
        JdkSource::RtJar {
            path: rt_path.clone()
        }
    );
    check_jdk_readable(&source).expect("rt.jar is readable");
    let entries = list_jdk_entries(&source).expect("list rt.jar entries");
    assert_eq!(
        entries,
        vec![(
            "java.lang.Object".to_string(),
            "java/lang/Object.class".to_string()
        )]
    );
    let read_back = read_jdk_class(&source, "java/lang/Object.class").expect("read from rt.jar");
    assert_eq!(read_back, minimal_class_bytes("java/lang/Object"));
    assert_eq!(jdk_boot_companion_jars(&rt_path).len(), 4);
    assert!(jdk_boot_companion_jars(&jdk8.join("lib/modules")).is_empty());

    // 2. `JdkSource::Unknown` returns `JdkError::NoJdk` across all entry points.
    assert!(matches!(
        check_jdk_readable(&JdkSource::Unknown),
        Err(JdkError::NoJdk)
    ));
    assert!(matches!(
        list_jdk_entries(&JdkSource::Unknown),
        Err(JdkError::NoJdk)
    ));
    assert!(matches!(
        read_jdk_class(&JdkSource::Unknown, "java/lang/Object.class"),
        Err(JdkError::NoJdk)
    ));
    assert_eq!(
        archive_version_fingerprint(&dir.path().join("missing.jar")),
        [0u8; 16]
    );

    // 3. `jimage_entries` keeps named nested classes (`Outer$Inner`), skips anonymous/local
    // (`Outer$1`, `Outer$1Local`, AND nested inside anonymous `Outer$1$Inner`).
    let img_bytes = build_jimage(
        1,
        0,
        &[
            ("java.base", "java/util", "Map$Entry", "class", 0, b"a"),
            ("java.base", "java/util", "Outer$1", "class", 0, b"b"),
            ("java.base", "java/util", "Outer$1Local", "class", 0, b"c"),
            ("java.base", "java/util", "Outer$1$Inner", "class", 0, b"d"),
            ("java.base", "java/util", "NotAClass", "txt", 0, b"e"),
        ],
    );
    let img_path = dir.path().join("modules");
    std::fs::write(&img_path, &img_bytes).unwrap();
    let img = JImage::open(&img_path).unwrap();
    let listed = jimage_entries(&img);
    assert_eq!(
        listed,
        vec![(
            "java.util.Map$Entry".to_string(),
            "/java.base/java/util/Map$Entry.class".to_string()
        )]
    );
    // 4. `ct.sym` applies the same anonymous/local inner-class filter (`Outer$1$Inner`).
    let ct_path = dir.path().join("ct.sym");
    {
        let mut w = zip::ZipWriter::new(File::create(&ct_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        for name in [
            "H/java.base/module-info.sig",
            "H/java.base/java/util/Map$Entry.sig",
            "H/java.base/java/util/Outer$1.sig",
            "H/java.base/java/util/Outer$1Local.sig",
            "H/java.base/java/util/Outer$1$Inner.sig",
        ] {
            w.start_file(name, opts).unwrap();
            w.write_all(b"sig").unwrap();
        }
        w.finish().unwrap();
    }
    let ct_idx = JarClassIndex::build_from_ct_sym(File::open(&ct_path).unwrap(), 17).unwrap();
    assert!(ct_idx.contains("java.util.Map$Entry"));
    assert!(!ct_idx.contains("java.util.Outer$1"));
    assert!(!ct_idx.contains("java.util.Outer$1Local"));
    assert!(!ct_idx.contains("java.util.Outer$1$Inner"));
}

fn push_utf8(pool: &mut Vec<Vec<u8>>, s: &str) -> u16 {
    let idx = (pool.len() + 1) as u16;
    let mut e = vec![1];
    e.extend_from_slice(&(s.len() as u16).to_be_bytes());
    e.extend_from_slice(s.as_bytes());
    pool.push(e);
    idx
}

fn push_tagged(pool: &mut Vec<Vec<u8>>, tag: u8, name_idx: u16) -> u16 {
    let idx = (pool.len() + 1) as u16;
    let mut e = vec![tag];
    e.extend_from_slice(&name_idx.to_be_bytes());
    pool.push(e);
    idx
}

/// Build a `module-info.class` with full JPMS attributes (`Module`, `ModulePackages`,
/// `ModuleResolution`, `@Deprecated(forRemoval = true)`).
fn full_module_info_bytes(module_name: &str, bad_resolution_len: bool) -> Vec<u8> {
    let mut pool: Vec<Vec<u8>> = Vec::new();
    let this_name = push_utf8(&mut pool, "module-info");
    let this_cls = push_tagged(&mut pool, 7, this_name);
    let mod_name_u = push_utf8(&mut pool, module_name);
    let mod_info = push_tagged(&mut pool, 19, mod_name_u); // CONSTANT_Module
    let req_name_u = push_utf8(&mut pool, "java.logging");
    let req_mod = push_tagged(&mut pool, 19, req_name_u);
    let pkg_u = push_utf8(&mut pool, "com/example/api");
    let pkg_ref = push_tagged(&mut pool, 20, pkg_u); // CONSTANT_Package
    let target_u = push_utf8(&mut pool, "com.example.client");
    let target_mod = push_tagged(&mut pool, 19, target_u);
    let open_pkg_u = push_utf8(&mut pool, "com/example/internal");
    let open_pkg = push_tagged(&mut pool, 20, open_pkg_u);
    let svc_u = push_utf8(&mut pool, "com/example/Spi");
    let svc_cls = push_tagged(&mut pool, 7, svc_u);
    let impl_u = push_utf8(&mut pool, "com/example/SpiImpl");
    let impl_cls = push_tagged(&mut pool, 7, impl_u);

    let mod_attr_name = push_utf8(&mut pool, "Module");
    let mp_attr_name = push_utf8(&mut pool, "ModulePackages");
    let mr_attr_name = push_utf8(&mut pool, "ModuleResolution");
    let rva_attr_name = push_utf8(&mut pool, "RuntimeVisibleAnnotations");
    let dep_desc = push_utf8(&mut pool, "Ljava/lang/Deprecated;");
    let for_removal = push_utf8(&mut pool, "forRemoval");
    let one_idx = (pool.len() + 1) as u16;
    pool.push({
        let mut e = vec![3];
        e.extend_from_slice(&1i32.to_be_bytes());
        e
    });

    // Module payload
    let mut mp = Vec::new();
    mp.extend_from_slice(&mod_info.to_be_bytes());
    mp.extend_from_slice(&0u16.to_be_bytes()); // flags
    mp.extend_from_slice(&0u16.to_be_bytes()); // version
    // requires: 1 (transitive | static_phase = 0x0020 | 0x0040)
    mp.extend_from_slice(&1u16.to_be_bytes());
    mp.extend_from_slice(&req_mod.to_be_bytes());
    mp.extend_from_slice(&0x0060u16.to_be_bytes());
    mp.extend_from_slice(&0u16.to_be_bytes());
    // exports: 1 qualified to com.example.client
    mp.extend_from_slice(&1u16.to_be_bytes());
    mp.extend_from_slice(&pkg_ref.to_be_bytes());
    mp.extend_from_slice(&0u16.to_be_bytes());
    mp.extend_from_slice(&1u16.to_be_bytes());
    mp.extend_from_slice(&target_mod.to_be_bytes());
    // opens: 1 unqualified
    mp.extend_from_slice(&1u16.to_be_bytes());
    mp.extend_from_slice(&open_pkg.to_be_bytes());
    mp.extend_from_slice(&0u16.to_be_bytes());
    mp.extend_from_slice(&0u16.to_be_bytes());
    // uses: 1
    mp.extend_from_slice(&1u16.to_be_bytes());
    mp.extend_from_slice(&svc_cls.to_be_bytes());
    // provides: 1 with 1 impl
    mp.extend_from_slice(&1u16.to_be_bytes());
    mp.extend_from_slice(&svc_cls.to_be_bytes());
    mp.extend_from_slice(&1u16.to_be_bytes());
    mp.extend_from_slice(&impl_cls.to_be_bytes());

    let mut mpkgs = Vec::new();
    mpkgs.extend_from_slice(&1u16.to_be_bytes());
    mpkgs.extend_from_slice(&pkg_ref.to_be_bytes());

    let mres: Vec<u8> = if bad_resolution_len {
        vec![0, 1, 2]
    } else {
        vec![0x00, 0x01] // DO_NOT_RESOLVE_BY_DEFAULT
    };

    let mut rva = Vec::new();
    rva.extend_from_slice(&1u16.to_be_bytes());
    rva.extend_from_slice(&dep_desc.to_be_bytes());
    rva.extend_from_slice(&1u16.to_be_bytes());
    rva.extend_from_slice(&for_removal.to_be_bytes());
    rva.push(b'Z');
    rva.extend_from_slice(&one_idx.to_be_bytes());

    let mut out = Vec::new();
    out.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&65u16.to_be_bytes());
    out.extend_from_slice(&((pool.len() + 1) as u16).to_be_bytes());
    for e in &pool {
        out.extend_from_slice(e);
    }
    out.extend_from_slice(&0x8000u16.to_be_bytes()); // ACC_MODULE
    out.extend_from_slice(&this_cls.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // super = 0
    out.extend_from_slice(&0u16.to_be_bytes()); // ifaces
    out.extend_from_slice(&0u16.to_be_bytes()); // fields
    out.extend_from_slice(&0u16.to_be_bytes()); // methods
    out.extend_from_slice(&4u16.to_be_bytes()); // 4 attributes
    for (name_idx, payload) in [
        (mod_attr_name, mp.as_slice()),
        (mp_attr_name, mpkgs.as_slice()),
        (mr_attr_name, mres.as_slice()),
        (rva_attr_name, rva.as_slice()),
    ] {
        out.extend_from_slice(&name_idx.to_be_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload);
    }
    out
}

#[test]
fn module_descriptor_decodes_full_attributes_and_incomplete_jimage_lists() {
    let bytes = full_module_info_bytes("com.example.mod", false);
    let desc = module_descriptor_from_class_bytes(&bytes).expect("valid module descriptor");
    assert_eq!(desc.name, "com.example.mod");
    assert_eq!(desc.requires.len(), 1);
    assert_eq!(desc.requires[0].name, "java.logging");
    assert!(desc.requires[0].transitive);
    assert!(desc.requires[0].is_static);
    assert_eq!(desc.exports.len(), 1);
    assert_eq!(desc.exports[0].package, "com.example.api");
    assert_eq!(
        desc.exports[0].targets,
        vec![SmolStr::new("com.example.client")]
    );
    assert_eq!(desc.opens.len(), 1);
    assert_eq!(desc.opens[0].package, "com.example.internal");
    assert!(desc.opens[0].targets.is_empty());
    assert_eq!(desc.uses, vec![SmolStr::new("com.example.Spi")]);
    assert_eq!(desc.provides.len(), 1);
    assert_eq!(desc.provides[0].service, "com.example.Spi");
    assert_eq!(
        desc.provides[0].implementations,
        vec![SmolStr::new("com.example.SpiImpl")]
    );
    assert_eq!(desc.packages, vec![SmolStr::new("com.example.api")]);
    assert!(desc.not_resolved_by_default);
    assert_eq!(desc.deprecation, Deprecation::ForRemoval);

    // Malformed `ModuleResolution` length != 2 returns None.
    assert!(
        module_descriptor_from_class_bytes(&full_module_info_bytes("com.example.mod", true))
            .is_none()
    );
    // Truncated bytes return None.
    assert!(module_descriptor_from_class_bytes(b"bad").is_none());

    // `decode_jdk_descriptors` on synthetic jimage: one valid module + one mismatched module name ->
    // keeps healthy sibling and marks `complete == false`.
    let dir = tempfile::tempdir().unwrap();
    let img_path = dir.path().join("modules");
    let good_mod = full_module_info_bytes("com.good", false);
    let wrong_mod = full_module_info_bytes("com.other", false);
    let img = build_jimage(
        1,
        0,
        &[
            ("com.good", "", "module-info", "class", 0, &good_mod),
            ("com.mismatch", "", "module-info", "class", 0, &wrong_mod),
        ],
    );
    std::fs::write(&img_path, &img).unwrap();
    let decoded = decode_jdk_descriptors(&img_path, None, [0; 16]);
    assert!(!decoded.complete);
    assert_eq!(decoded.descriptors.len(), 1);
    assert_eq!(decoded.descriptors[0].name, "com.good");

    // Unrecognized filename returns empty, incomplete list.
    let unknown = dir.path().join("other.bin");
    std::fs::write(&unknown, b"nope").unwrap();
    let dec_unknown = decode_jdk_descriptors(&unknown, None, [0; 16]);
    assert!(dec_unknown.descriptors.is_empty());
    assert!(!dec_unknown.complete);
}

#[test]
fn jar_klib_automatic_module_and_project_structure_edge_cases() {
    let dir = tempfile::tempdir().unwrap();

    // 1. `automatic_module_name` leading/trailing separators & `exploded_module` with corrupt descriptor.
    let sep_jar = dir.path().join("---foo---.jar");
    {
        let mut w = zip::ZipWriter::new(File::create(&sep_jar).unwrap());
        w.start_file("a/A.class", zip::write::SimpleFileOptions::default())
            .unwrap();
        w.finish().unwrap();
    }
    assert_eq!(automatic_module_name(&sep_jar).as_deref(), Some("foo"));
    let bad_dir = dir.path().join("exploded");
    std::fs::create_dir_all(&bad_dir).unwrap();
    std::fs::write(bad_dir.join("module-info.class"), b"corrupt").unwrap();
    assert!(exploded_module(&bad_dir).is_none());

    // 2. Multi-release JAR with both versions/11 and versions/17 module descriptors picks highest <= release.
    let mr_path = dir.path().join("mr.jar");
    {
        let mut w = zip::ZipWriter::new(File::create(&mr_path).unwrap());
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("META-INF/MANIFEST.MF", opts).unwrap();
        w.write_all(b"Manifest-Version: 1.0\r\nMulti-Release: true\r\n")
            .unwrap();
        w.start_file("META-INF/versions/11/module-info.class", opts)
            .unwrap();
        w.write_all(&full_module_info_bytes("mod.v11", false))
            .unwrap();
        w.start_file("META-INF/versions/17/module-info.class", opts)
            .unwrap();
        w.write_all(&full_module_info_bytes("mod.v17", false))
            .unwrap();
        w.finish().unwrap();
    }
    let (m11, _) = identified_jar_module(&mr_path, Some(11));
    assert_eq!(m11.unwrap().name, "mod.v11");
    let (m17, _) = identified_jar_module(&mr_path, Some(17));
    assert_eq!(m17.unwrap().name, "mod.v17");

    // 3. `JarReader::read_class_bytes` returns `EntryNotFound` for missing class, and
    // `manifest_class_path` rejects invalid `%` escapes and `?query`/`#frag`.
    let mut reader = JarReader::from_path(&mr_path).unwrap();
    assert!(matches!(
        reader.read_class_bytes("missing/C.class"),
        Err(JarReadError::EntryNotFound(_))
    ));
    let bad_cp_path = dir.path().join("badcp.jar");
    {
        let mut w = zip::ZipWriter::new(File::create(&bad_cp_path).unwrap());
        w.start_file(
            "META-INF/MANIFEST.MF",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        w.write_all(b"Class-Path: ok.jar bad%2.jar bad%GG.jar q.jar?x=1 f.jar#h\r\n")
            .unwrap();
        w.finish().unwrap();
    }
    let cp = manifest_class_path(&bad_cp_path);
    assert_eq!(cp, vec![dir.path().join("ok.jar")]);

    // 4. `retag_unicode_extra_fields` returns false on too-short buffers and ZIP64 archives.
    let mut short = vec![0u8; 10];
    assert!(!retag_unicode_extra_fields(&mut short, |_| {}));
    assert!(
        JarClassIndex::build_from_ct_sym(File::open(&mr_path).unwrap(), 5)
            .unwrap()
            .is_empty()
    );
    assert!(
        JarClassIndex::build_from_ct_sym(File::open(&mr_path).unwrap(), 36)
            .unwrap()
            .is_empty()
    );

    // 5. `klib`: `is_klib_path`, empty `unique_name=` -> `None`, corrupt `.knm` skipped.
    assert!(is_klib_path(std::path::Path::new("foo.klib")));
    assert!(!is_klib_path(std::path::Path::new("foo.jar")));
    let klib_bytes = {
        let mut cur = Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut cur);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("default/manifest", opts).unwrap();
        w.write_all(b"unique_name=   \n").unwrap();
        w.start_file("default/linkdata/package_p/0_p.knm", opts)
            .unwrap();
        w.write_all(b"\xff\xff\xff").unwrap(); // corrupt fragment skipped
        w.finish().unwrap();
        cur.into_inner()
    };
    let klib_res = read_klib(&mut zip::ZipArchive::new(Cursor::new(klib_bytes)).unwrap()).unwrap();
    assert_eq!(klib_res.unique_name, None);
    assert!(klib_res.classes.is_empty());
    assert!(CompositeArchive::from_file(&mr_path, File::open(&mr_path).unwrap()).is_none());

    // 6. `ProjectStructure`: cycle in `dependsOn` terminates cleanly; `ConcreteArtifact` on disjoint variants.
    let json = r#"{"projectStructure": {
      "formatVersion": "0.3.3",
      "variants": [
        {"name": "jvmApiElements", "sourceSet": ["jvmMain", "commonMain"]},
        {"name": "jsApiElements", "sourceSet": ["jsMain"]}
      ],
      "sourceSets": [
        {"name": "a", "dependsOn": ["b"]},
        {"name": "b", "dependsOn": ["a"]},
        {"name": "jvmMain", "dependsOn": ["commonMain"]},
        {"name": "commonMain", "dependsOn": []}
      ]
    }}"#;
    let ps = ProjectStructure::parse(json.as_bytes()).unwrap();
    let vis = ps.visible_source_sets_for(
        &[PlatformResolution::<&str>::ConcreteArtifact],
        KmpMetadataVisibility::ResolvedPlatforms,
    );
    assert!(vis.is_empty());
    let cycle_json = r#"{"projectStructure": {
      "formatVersion": "0.3.3",
      "variants": [{"name": "v", "sourceSet": ["a", "b"]}],
      "sourceSets": [
        {"name": "a", "dependsOn": ["b"]},
        {"name": "b", "dependsOn": ["a"]}
      ]
    }}"#;
    let ps_cycle = ProjectStructure::parse(cycle_json.as_bytes()).unwrap();
    let ordered = ps_cycle.visible_source_sets_for(
        &[PlatformResolution::Variants(&["v"])],
        KmpMetadataVisibility::AllPlatforms,
    );
    assert_eq!(ordered.len(), 2);
}
