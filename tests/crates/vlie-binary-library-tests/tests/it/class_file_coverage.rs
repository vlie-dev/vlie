// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use smol_str::SmolStr;
use vlie_binary_declarations::class_stub::{
    ConstantValue, Deprecation, MemberNullability, PreviewApi, TypeArg, TypeRef, UnreadableClass,
    Visibility,
};
use vlie_class_file::class_parser::{invalid_utf8_in_pool, loaded_strings, read_class};
use vlie_class_file::class_references::{
    ClassReferences, Collector, NamePool, top_level_class_key,
};
use vlie_class_file::parse_class_from_bytes;
use vlie_class_file::signature::{
    SignatureError, parse_class_signature, parse_field_signature, parse_method_signature,
};

struct ClassBuilder {
    major: u16,
    minor: u16,
    access: u16,
    pool: Vec<Vec<u8>>,
    this_class: u16,
    super_class: u16,
    interfaces: Vec<u16>,
    fields: Vec<Vec<u8>>,
    methods: Vec<Vec<u8>>,
    attributes: Vec<Vec<u8>>,
}

impl ClassBuilder {
    fn new(major: u16, access: u16, this_name: &str, super_name: &str) -> Self {
        let mut b = Self {
            major,
            minor: 0,
            access,
            pool: Vec::new(),
            this_class: 0,
            super_class: 0,
            interfaces: Vec::new(),
            fields: Vec::new(),
            methods: Vec::new(),
            attributes: Vec::new(),
        };
        b.this_class = b.class_ref(this_name);
        b.super_class = b.class_ref(super_name);
        b
    }

    fn utf8(&mut self, s: &str) -> u16 {
        self.utf8_raw(s.as_bytes())
    }

    fn utf8_raw(&mut self, bytes: &[u8]) -> u16 {
        let idx = (self.pool.len() + 1) as u16;
        let mut entry = vec![1];
        entry.extend_from_slice(&(bytes.len() as u16).to_be_bytes());
        entry.extend_from_slice(bytes);
        self.pool.push(entry);
        idx
    }

    fn class_ref(&mut self, internal: &str) -> u16 {
        let name_idx = self.utf8(internal);
        let idx = (self.pool.len() + 1) as u16;
        let mut entry = vec![7];
        entry.extend_from_slice(&name_idx.to_be_bytes());
        self.pool.push(entry);
        idx
    }

    fn string_const(&mut self, s: &str) -> u16 {
        let utf8_idx = self.utf8(s);
        let idx = (self.pool.len() + 1) as u16;
        let mut entry = vec![8];
        entry.extend_from_slice(&utf8_idx.to_be_bytes());
        self.pool.push(entry);
        idx
    }

    fn int_const(&mut self, v: i32) -> u16 {
        let idx = (self.pool.len() + 1) as u16;
        let mut entry = vec![3];
        entry.extend_from_slice(&v.to_be_bytes());
        self.pool.push(entry);
        idx
    }

    fn float_const(&mut self, v: f32) -> u16 {
        let idx = (self.pool.len() + 1) as u16;
        let mut entry = vec![4];
        entry.extend_from_slice(&v.to_bits().to_be_bytes());
        self.pool.push(entry);
        idx
    }

    fn long_const(&mut self, v: i64) -> u16 {
        let idx = (self.pool.len() + 1) as u16;
        let mut entry = vec![5];
        entry.extend_from_slice(&v.to_be_bytes());
        self.pool.push(entry);
        // Second slot placeholder (not emitted in wire bytes, just tracks index!).
        self.pool.push(Vec::new());
        idx
    }

    fn double_const(&mut self, v: f64) -> u16 {
        let idx = (self.pool.len() + 1) as u16;
        let mut entry = vec![6];
        entry.extend_from_slice(&v.to_bits().to_be_bytes());
        self.pool.push(entry);
        self.pool.push(Vec::new());
        idx
    }

    fn attr(&mut self, name: &str, payload: &[u8]) -> Vec<u8> {
        let name_idx = self.utf8(name);
        let mut out = Vec::with_capacity(6 + payload.len());
        out.extend_from_slice(&name_idx.to_be_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    fn add_field(&mut self, access: u16, name: &str, desc: &str, attrs: Vec<Vec<u8>>) {
        let name_idx = self.utf8(name);
        let desc_idx = self.utf8(desc);
        let mut f = Vec::new();
        f.extend_from_slice(&access.to_be_bytes());
        f.extend_from_slice(&name_idx.to_be_bytes());
        f.extend_from_slice(&desc_idx.to_be_bytes());
        f.extend_from_slice(&(attrs.len() as u16).to_be_bytes());
        for a in attrs {
            f.extend_from_slice(&a);
        }
        self.fields.push(f);
    }

    fn add_method(&mut self, access: u16, name: &str, desc: &str, attrs: Vec<Vec<u8>>) {
        let name_idx = self.utf8(name);
        let desc_idx = self.utf8(desc);
        let mut m = Vec::new();
        m.extend_from_slice(&access.to_be_bytes());
        m.extend_from_slice(&name_idx.to_be_bytes());
        m.extend_from_slice(&desc_idx.to_be_bytes());
        m.extend_from_slice(&(attrs.len() as u16).to_be_bytes());
        for a in attrs {
            m.extend_from_slice(&a);
        }
        self.methods.push(m);
    }

    fn build(self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&0xCAFE_BABEu32.to_be_bytes());
        out.extend_from_slice(&self.minor.to_be_bytes());
        out.extend_from_slice(&self.major.to_be_bytes());
        out.extend_from_slice(&((self.pool.len() + 1) as u16).to_be_bytes());
        for entry in &self.pool {
            out.extend_from_slice(entry);
        }
        out.extend_from_slice(&self.access.to_be_bytes());
        out.extend_from_slice(&self.this_class.to_be_bytes());
        out.extend_from_slice(&self.super_class.to_be_bytes());
        out.extend_from_slice(&(self.interfaces.len() as u16).to_be_bytes());
        for iface in &self.interfaces {
            out.extend_from_slice(&iface.to_be_bytes());
        }
        out.extend_from_slice(&(self.fields.len() as u16).to_be_bytes());
        for f in &self.fields {
            out.extend_from_slice(f);
        }
        out.extend_from_slice(&(self.methods.len() as u16).to_be_bytes());
        for m in &self.methods {
            out.extend_from_slice(m);
        }
        out.extend_from_slice(&(self.attributes.len() as u16).to_be_bytes());
        for a in &self.attributes {
            out.extend_from_slice(a);
        }
        out
    }
}

fn encode_annotation(type_idx: u16, elements: &[(u16, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&type_idx.to_be_bytes());
    out.extend_from_slice(&(elements.len() as u16).to_be_bytes());
    for (name_idx, val) in elements {
        out.extend_from_slice(&name_idx.to_be_bytes());
        out.extend_from_slice(val);
    }
    out
}

fn encode_annotations_payload(annotations: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(annotations.len() as u16).to_be_bytes());
    for a in annotations {
        out.extend_from_slice(a);
    }
    out
}

#[test]
fn class_parser_decodes_permitted_subclasses_records_and_field_constants() {
    let mut b = ClassBuilder::new(65, 0x0021, "p/SealedRec", "java/lang/Record");
    // PermittedSubclasses: [p/SubA, p/SubB]
    let sub_a = b.class_ref("p/SubA");
    let sub_b = b.class_ref("p/SubB");
    let mut perm = Vec::new();
    perm.extend_from_slice(&2u16.to_be_bytes());
    perm.extend_from_slice(&sub_a.to_be_bytes());
    perm.extend_from_slice(&sub_b.to_be_bytes());
    let perm_attr = b.attr("PermittedSubclasses", &perm);
    b.attributes.push(perm_attr);

    // Record attribute with 2 components: `items: List<String>` (with Signature) and `count: int` (descriptor only).
    let items_name = b.utf8("items");
    let items_desc = b.utf8("Ljava/util/List;");
    let items_sig = b.utf8("Ljava/util/List<Ljava/lang/String;>;");
    let sig_attr = b.attr("Signature", &items_sig.to_be_bytes());
    let count_name = b.utf8("count");
    let count_desc = b.utf8("I");
    let mut rec = Vec::new();
    rec.extend_from_slice(&2u16.to_be_bytes());
    rec.extend_from_slice(&items_name.to_be_bytes());
    rec.extend_from_slice(&items_desc.to_be_bytes());
    rec.extend_from_slice(&1u16.to_be_bytes());
    rec.extend_from_slice(&sig_attr);
    rec.extend_from_slice(&count_name.to_be_bytes());
    rec.extend_from_slice(&count_desc.to_be_bytes());
    rec.extend_from_slice(&0u16.to_be_bytes());
    let rec_attr = b.attr("Record", &rec);
    b.attributes.push(rec_attr);

    // Final fields with all 5 ConstantValue types + non-final field whose ConstantValue is ignored.
    let ci = b.int_const(42);
    let cl = b.long_const(9_000_000_000);
    let cf = b.float_const(1.5);
    let cd = b.double_const(2.25);
    let cs = b.string_const("hello");
    let c_int_attr = b.attr("ConstantValue", &ci.to_be_bytes());
    b.add_field(0x0019, "I", "I", vec![c_int_attr]); // public static final
    let c_long_attr = b.attr("ConstantValue", &cl.to_be_bytes());
    b.add_field(0x0019, "L", "J", vec![c_long_attr]);
    let c_float_attr = b.attr("ConstantValue", &cf.to_be_bytes());
    b.add_field(0x0019, "F", "F", vec![c_float_attr]);
    let c_double_attr = b.attr("ConstantValue", &cd.to_be_bytes());
    b.add_field(0x0019, "D", "D", vec![c_double_attr]);
    let c_str_attr = b.attr("ConstantValue", &cs.to_be_bytes());
    b.add_field(0x0019, "S", "Ljava/lang/String;", vec![c_str_attr]);
    let c_non_final = b.attr("ConstantValue", &ci.to_be_bytes());
    b.add_field(0x0009, "NON_FINAL", "I", vec![c_non_final]);

    let stub = parse_class_from_bytes(&b.build()).expect("valid class");
    assert_eq!(
        stub.permitted_subclasses,
        vec![TypeRef::simple("p.SubA"), TypeRef::simple("p.SubB")]
    );
    assert_eq!(
        stub.record_components,
        vec![
            (
                SmolStr::new("items"),
                TypeRef::generic(
                    "java.util.List",
                    vec![TypeArg::Type(TypeRef::simple("java.lang.String"))]
                )
            ),
            (SmolStr::new("count"), TypeRef::simple("int")),
        ]
    );
    assert_eq!(
        stub.field_constants,
        vec![
            (SmolStr::new("I"), ConstantValue::Int(42)),
            (SmolStr::new("L"), ConstantValue::Long(9_000_000_000)),
            (SmolStr::new("F"), ConstantValue::Float(1.5_f32.to_bits())),
            (SmolStr::new("D"), ConstantValue::Double(2.25_f64.to_bits())),
            (
                SmolStr::new("S"),
                ConstantValue::String(SmolStr::new("hello"))
            ),
        ]
    );
    assert!(stub.unreadable.is_none());

    // Bad ConstantValue: out-of-range byte (`1000` for `B` field) marks stub `Rejected`.
    let mut bad = ClassBuilder::new(65, 0x0021, "p/BadConst", "java/lang/Object");
    let big = bad.int_const(1000);
    let bad_attr = bad.attr("ConstantValue", &big.to_be_bytes());
    bad.add_field(0x0019, "B", "B", vec![bad_attr]);
    let bad_stub = parse_class_from_bytes(&bad.build()).expect("class parses with rejection");
    assert!(matches!(
        bad_stub.unreadable,
        Some(UnreadableClass::Rejected(_))
    ));
}

#[test]
fn class_parser_decodes_jdk_and_annotation_metadata_flags() {
    let mut b = ClassBuilder::new(65, 0x2601, "p/MyAnn", "java/lang/Object");
    // Class annotations:
    // - @Deprecated(forRemoval = true)
    // - @jdk.internal.ValueBased
    // - @java.lang.annotation.Documented
    // - @jdk.internal.javac.PreviewFeature(reflective = true)
    // - @jdk.Profile+Annotation(value = 3)
    // - @java.lang.annotation.Target({TYPE, METHOD})
    // - @java.lang.annotation.Retention(other = SOURCE, value = RUNTIME) -> must read RUNTIME!
    // - @javax.annotation.processing.SupportedSourceVersion(RELEASE_21)
    // - @javax.annotation.processing.SupportedAnnotationTypes("*")
    // - @javax.annotation.processing.SupportedOptions({"optA"})
    let dep_desc = b.utf8("Ljava/lang/Deprecated;");
    let for_removal = b.utf8("forRemoval");
    let one = b.int_const(1);
    let ann_dep = encode_annotation(
        dep_desc,
        &[(for_removal, {
            let mut v = vec![b'Z'];
            v.extend_from_slice(&one.to_be_bytes());
            v
        })],
    );

    let vb_desc = b.utf8("Ljdk/internal/ValueBased;");
    let ann_vb = encode_annotation(vb_desc, &[]);

    let doc_desc = b.utf8("Ljava/lang/annotation/Documented;");
    let ann_doc = encode_annotation(doc_desc, &[]);

    let prev_desc = b.utf8("Ljdk/internal/javac/PreviewFeature;");
    let reflective_name = b.utf8("reflective");
    let ann_prev = encode_annotation(
        prev_desc,
        &[(reflective_name, {
            let mut v = vec![b'Z'];
            v.extend_from_slice(&one.to_be_bytes());
            v
        })],
    );

    let prof_desc = b.utf8("Ljdk/Profile+Annotation;");
    let val_name = b.utf8("value");
    let three = b.int_const(3);
    let ann_prof = encode_annotation(
        prof_desc,
        &[(val_name, {
            let mut v = vec![b'I'];
            v.extend_from_slice(&three.to_be_bytes());
            v
        })],
    );

    let target_desc = b.utf8("Ljava/lang/annotation/Target;");
    let elem_type = b.utf8("Ljava/lang/annotation/ElementType;");
    let type_c = b.utf8("TYPE");
    let method_c = b.utf8("METHOD");
    let ann_target = encode_annotation(
        target_desc,
        &[(val_name, {
            let mut v = vec![b'['];
            v.extend_from_slice(&2u16.to_be_bytes());
            for c in [type_c, method_c] {
                v.push(b'e');
                v.extend_from_slice(&elem_type.to_be_bytes());
                v.extend_from_slice(&c.to_be_bytes());
            }
            v
        })],
    );

    let ret_desc = b.utf8("Ljava/lang/annotation/Retention;");
    let policy_type = b.utf8("Ljava/lang/annotation/RetentionPolicy;");
    let other_name = b.utf8("other");
    let source_c = b.utf8("SOURCE");
    let runtime_c = b.utf8("RUNTIME");
    let ann_ret = encode_annotation(
        ret_desc,
        &[
            (other_name, {
                let mut v = vec![b'e'];
                v.extend_from_slice(&policy_type.to_be_bytes());
                v.extend_from_slice(&source_c.to_be_bytes());
                v
            }),
            (val_name, {
                let mut v = vec![b'e'];
                v.extend_from_slice(&policy_type.to_be_bytes());
                v.extend_from_slice(&runtime_c.to_be_bytes());
                v
            }),
        ],
    );

    let ssv_desc = b.utf8("Ljavax/annotation/processing/SupportedSourceVersion;");
    let sv_type = b.utf8("Ljavax/lang/model/SourceVersion;");
    let rel21 = b.utf8("RELEASE_21");
    let ann_ssv = encode_annotation(
        ssv_desc,
        &[(val_name, {
            let mut v = vec![b'e'];
            v.extend_from_slice(&sv_type.to_be_bytes());
            v.extend_from_slice(&rel21.to_be_bytes());
            v
        })],
    );

    let sat_desc = b.utf8("Ljavax/annotation/processing/SupportedAnnotationTypes;");
    let star_str = b.utf8("*");
    let ann_sat = encode_annotation(
        sat_desc,
        &[(val_name, {
            let mut v = vec![b's'];
            v.extend_from_slice(&star_str.to_be_bytes());
            v
        })],
    );

    let so_desc = b.utf8("Ljavax/annotation/processing/SupportedOptions;");
    let opt_a = b.utf8("optA");
    let ann_so = encode_annotation(
        so_desc,
        &[(val_name, {
            let mut v = vec![b'['];
            v.extend_from_slice(&1u16.to_be_bytes());
            v.push(b's');
            v.extend_from_slice(&opt_a.to_be_bytes());
            v
        })],
    );

    let rva_payload = encode_annotations_payload(&[
        ann_dep, ann_vb, ann_doc, ann_prev, ann_prof, ann_target, ann_ret, ann_ssv, ann_sat, ann_so,
    ]);
    let rva_attr = b.attr("RuntimeVisibleAnnotations", &rva_payload);
    b.attributes.push(rva_attr);

    // Method with @SafeVarargs and @jdk.internal.javac.Restricted + MethodParameters.
    let sv_desc = b.utf8("Ljava/lang/SafeVarargs;");
    let res_desc = b.utf8("Ljdk/internal/javac/Restricted;");
    let m_rva = encode_annotations_payload(&[
        encode_annotation(sv_desc, &[]),
        encode_annotation(res_desc, &[]),
    ]);
    let m_rva_attr = b.attr("RuntimeVisibleAnnotations", &m_rva);
    let p0_name = b.utf8("items");
    let mut mp = vec![1u8];
    mp.extend_from_slice(&p0_name.to_be_bytes());
    mp.extend_from_slice(&0u16.to_be_bytes());
    let mp_attr = b.attr("MethodParameters", &mp);
    b.add_method(
        0x0099, // public static final varargs
        "call",
        "([Ljava/lang/Object;)V",
        vec![m_rva_attr, mp_attr],
    );

    // InnerClasses listing one normal member class `Child` and one synthetic member class `Synth`.
    let child_cls = b.class_ref("p/MyAnn$Child");
    let child_name = b.utf8("Child");
    let synth_cls = b.class_ref("p/MyAnn$Synth");
    let synth_name = b.utf8("Synth");
    let outer_cls = b.this_class;
    let mut ic = Vec::new();
    ic.extend_from_slice(&2u16.to_be_bytes());
    ic.extend_from_slice(&child_cls.to_be_bytes());
    ic.extend_from_slice(&outer_cls.to_be_bytes());
    ic.extend_from_slice(&child_name.to_be_bytes());
    ic.extend_from_slice(&0x0001u16.to_be_bytes()); // public
    ic.extend_from_slice(&synth_cls.to_be_bytes());
    ic.extend_from_slice(&outer_cls.to_be_bytes());
    ic.extend_from_slice(&synth_name.to_be_bytes());
    ic.extend_from_slice(&0x1001u16.to_be_bytes()); // public synthetic
    let ic_attr = b.attr("InnerClasses", &ic);
    b.attributes.push(ic_attr);

    let stub = parse_class_from_bytes(&b.build()).expect("valid annotated class");
    assert_eq!(stub.deprecation, Deprecation::ForRemoval);
    assert!(stub.value_based);
    assert!(stub.documented);
    assert_eq!(stub.preview, PreviewApi::Reflective);
    assert_eq!(stub.profile, Some(3));
    assert_eq!(
        stub.annotation_targets,
        Some(vec![SmolStr::new("TYPE"), SmolStr::new("METHOD")])
    );
    assert_eq!(stub.read_notes.retention.as_deref(), Some("RUNTIME"));
    assert_eq!(
        stub.processor_support.source_version.as_deref(),
        Some("RELEASE_21")
    );
    assert_eq!(
        stub.processor_support.annotation_types,
        Some(vec![SmolStr::new("*")])
    );
    assert_eq!(
        stub.processor_support.options,
        Some(vec![SmolStr::new("optA")])
    );
    assert_eq!(stub.safe_varargs_members, vec![0]);
    assert!(stub.members[0].restricted);
    assert_eq!(
        stub.members[0].signature.param_names.as_ref(),
        &[Some(SmolStr::new("items"))]
    );
    assert_eq!(stub.member_classes, vec![SmolStr::new("Child")]);

    // Anonymous class + InnerClasses visibility (Protected).
    let mut anon = ClassBuilder::new(65, 0x0021, "p/Outer$1", "java/lang/Object");
    let anon_this = anon.this_class;
    let anon_outer = anon.class_ref("p/Outer");
    let mut ic_anon = Vec::new();
    ic_anon.extend_from_slice(&1u16.to_be_bytes());
    ic_anon.extend_from_slice(&anon_this.to_be_bytes());
    ic_anon.extend_from_slice(&anon_outer.to_be_bytes());
    ic_anon.extend_from_slice(&0u16.to_be_bytes()); // inner_name_index = 0 -> anonymous!
    ic_anon.extend_from_slice(&0x0004u16.to_be_bytes()); // ACC_PROTECTED
    let ic_anon_attr = anon.attr("InnerClasses", &ic_anon);
    anon.attributes.push(ic_anon_attr);
    let anon_stub = parse_class_from_bytes(&anon.build()).expect("anonymous class");
    assert!(anon_stub.is_anonymous);
    assert_eq!(anon_stub.visibility, Visibility::Protected);
    assert!(anon_stub.is_inner);
    assert_eq!(anon_stub.enclosing_class.as_deref(), Some("p.Outer"));
}

#[test]
fn old_interface_methods_and_future_attributes_follow_javac_rules() {
    // Major 51 (< 52) interface with non-abstract method `m` is Rejected; `<clinit>` alone is allowed.
    let mut ok_iface = ClassBuilder::new(51, 0x0601, "p/OldIfaceOk", "java/lang/Object");
    ok_iface.add_method(0x0008, "<clinit>", "()V", Vec::new());
    // Attach a `PermittedSubclasses` attribute (Java 17 = major 61) on a major 51 class -> future_attributes!
    let sub = ok_iface.class_ref("p/Sub");
    let mut perm = Vec::new();
    perm.extend_from_slice(&1u16.to_be_bytes());
    perm.extend_from_slice(&sub.to_be_bytes());
    let perm_attr = ok_iface.attr("PermittedSubclasses", &perm);
    ok_iface.attributes.push(perm_attr);
    let ok_stub = parse_class_from_bytes(&ok_iface.build()).expect("old iface with <clinit>");
    assert!(ok_stub.unreadable.is_none());
    assert_eq!(
        ok_stub.read_notes.future_attributes,
        vec![SmolStr::new("PermittedSubclasses")]
    );

    let mut bad_iface = ClassBuilder::new(51, 0x0601, "p/OldIfaceBad", "java/lang/Object");
    bad_iface.add_method(0x0001, "defMethod", "()V", Vec::new());
    let bad_stub = parse_class_from_bytes(&bad_iface.build()).expect("parses as rejected");
    assert!(matches!(
        bad_stub.unreadable,
        Some(UnreadableClass::Rejected(_))
    ));
}

#[test]
fn limits_and_class_file_reject_zero_pool_bad_stack_map_and_invalid_utf8() {
    // 1. Regression: `constant_pool_count == 0` must be rejected by `ClassCursor::pool` (and `read_class`, `NamePool::read`, `invalid_utf8_in_pool`).
    let zero_pool = [0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65, 0, 0];
    assert!(read_class(&zero_pool).is_err());
    assert!(NamePool::read(&zero_pool).is_none());
    assert_eq!(invalid_utf8_in_pool(&zero_pool), None);

    // 2. Modified UTF-8 boundary cases: NUL (0x00), truncated 2-byte (0xC2), truncated 3-byte (0xE0 0x80), 4-byte (0xF0 0x9F 0x98 0x80).
    for bad_seq in [
        &[0x00][..],
        &[0xC2][..],
        &[0xC2, 0x20][..],
        &[0xE0, 0x80][..],
        &[0xF0, 0x9F, 0x98, 0x80][..],
    ] {
        let mut b = ClassBuilder::new(65, 0x0021, "p/Utf8", "java/lang/Object");
        let _ = b.utf8_raw(bad_seq);
        let bytes = b.build();
        assert_eq!(
            invalid_utf8_in_pool(&bytes),
            Some(true),
            "expected invalid modified UTF-8 for {bad_seq:02X?}"
        );
        let stub = parse_class_from_bytes(&bytes).expect("lenient repair succeeds");
        assert!(stub.read_notes.invalid_utf8);
    }

    // 3. `loaded_strings` boundary cases: oversized code, empty [ARETURN], trailing byte after ARETURN, iconst/bipush/anewarray/dup/aastore.
    let mut b = ClassBuilder::new(65, 0x0021, "p/Bundle", "java/lang/Object");
    let k = b.string_const("k1");
    let v = b.string_const("v1");
    let class_bytes = b.build();
    let oversized = vec![0xB0u8; usize::from(u16::MAX) + 1];
    assert_eq!(loaded_strings(&class_bytes, &oversized), None);
    assert_eq!(loaded_strings(&class_bytes, &[0xB0]), Some(Vec::new()));
    assert_eq!(loaded_strings(&class_bytes, &[0xB0, 0x00]), None);
    let code = [
        0x03, // iconst_0
        0x10,
        0x02, // bipush 2
        0xBD,
        0x00,
        0x01, // anewarray
        0x59, // dup
        0x12,
        k as u8, // ldc k1
        0x13,
        (v >> 8) as u8,
        v as u8, // ldc_w v1
        0x53,    // aastore
        0xB0,    // areturn
    ];
    assert_eq!(
        loaded_strings(&class_bytes, &code),
        Some(vec![SmolStr::new("k1"), SmolStr::new("v1")])
    );

    // 4. Trailing byte inside known attribute (`SourceFile` expects 2 bytes, given 3) is rejected by limits.
    let mut trailing = ClassBuilder::new(65, 0x0021, "p/Trail", "java/lang/Object");
    let sf = trailing.utf8("Trail.java");
    let mut sf_payload = sf.to_be_bytes().to_vec();
    sf_payload.push(0); // extra trailing byte
    let sf_attr = trailing.attr("SourceFile", &sf_payload);
    trailing.attributes.push(sf_attr);
    assert!(read_class(&trailing.build()).is_err());

    // 5. Invalid StackMapTable frame tag `128` inside a method `Code` attribute is rejected by limits.
    let mut sm = ClassBuilder::new(65, 0x0021, "p/BadStackMap", "java/lang/Object");
    let smt_attr = sm.attr("StackMapTable", &[0, 1, 128]); // 1 frame with reserved tag 128
    let mut code_payload = Vec::new();
    code_payload.extend_from_slice(&1u16.to_be_bytes()); // max_stack
    code_payload.extend_from_slice(&1u16.to_be_bytes()); // max_locals
    code_payload.extend_from_slice(&1u32.to_be_bytes()); // code_length = 1
    code_payload.push(0xB1); // return
    code_payload.extend_from_slice(&0u16.to_be_bytes()); // exception_table_length
    code_payload.extend_from_slice(&1u16.to_be_bytes()); // attributes_count
    code_payload.extend_from_slice(&smt_attr);
    let code_attr = sm.attr("Code", &code_payload);
    sm.add_method(0x0001, "m", "()V", vec![code_attr]);
    assert!(read_class(&sm.build()).is_err());
}

#[test]
fn class_references_handles_non_bmp_leading_dollar_and_joined_archives() {
    // 1. Leading `$` in simple name stays part of top-level key, while nested `$` strips to outer.
    assert_eq!(
        top_level_class_key("p/$Foo"),
        top_level_class_key("p/$Foo$Bar")
    );
    assert_ne!(top_level_class_key("p/$Foo"), top_level_class_key("p/"));
    assert_eq!(
        top_level_class_key("$Top"),
        top_level_class_key("$Top$Nested")
    );

    // 2. Non-BMP surrogate pair in UTF-8 pool (`0xED 0xA0 0x80 0xED 0xB0 0x80`) opens references.
    let mut non_bmp = ClassBuilder::new(65, 0x0021, "p/Emoji", "java/lang/Object");
    let _ = non_bmp.utf8_raw(&[0xED, 0xA0, 0x80, 0xED, 0xB0, 0x80]);
    let mut col = Collector::default();
    col.class_file(&non_bmp.build());
    col.declare("p.Emoji"); // declare after open is a no-op
    let refs = col.finish();
    assert!(refs.may_name(top_level_class_key("anything/AtAll")));

    // 3. `ClassReferences::joined` unions multiple non-open archives and keeps them closed.
    let mut a = ClassBuilder::new(65, 0x0021, "p/A", "java/lang/Object");
    let _ = a.class_ref("ext/One");
    let _ = a.class_ref("[Ljava/lang/String;"); // array CONSTANT_Class skipped by class_names()
    let mut col_a = Collector::default();
    col_a.declare("p.A");
    col_a.class_file(&a.build());
    let refs_a = col_a.finish();

    let mut b = ClassBuilder::new(65, 0x0021, "p/B", "java/lang/Object");
    let _ = b.class_ref("ext/Two");
    let mut col_b = Collector::default();
    col_b.declare("p.B");
    col_b.class_file(&b.build());
    let refs_b = col_b.finish();

    let joined = ClassReferences::joined([&refs_a, &refs_b]);
    assert!(joined.may_name(top_level_class_key("ext/One")));
    assert!(joined.may_name(top_level_class_key("ext/Two")));
    assert!(!joined.may_name(top_level_class_key("ext/NeverNamed")));
}

#[test]
fn nullability_excludes_array_element_annotations_and_deduplicates_scopes() {
    let mut b = ClassBuilder::new(65, 0x0021, "p/ArrNull", "java/lang/Object");
    // Invisible scope annotations with duplicate `@NullMarked`.
    let nm_desc = b.utf8("Lorg/jspecify/annotations/NullMarked;");
    let ria = encode_annotations_payload(&[
        encode_annotation(nm_desc, &[]),
        encode_annotation(nm_desc, &[]),
    ]);
    let ria_attr = b.attr("RuntimeInvisibleAnnotations", &ria);
    b.attributes.push(ria_attr);

    // Array field `String[] arr` carrying dual-target `@Nullable` in BOTH
    // RuntimeInvisibleAnnotations AND RuntimeInvisibleTypeAnnotations at `DeeperArray` (path_kind = 0).
    // Because the type-use path points at the element (`DeeperArray`), the array itself must stay Unknown!
    let nullable_desc = b.utf8("Lorg/jspecify/annotations/Nullable;");
    let field_ria = encode_annotations_payload(&[encode_annotation(nullable_desc, &[])]);
    let field_ria_attr = b.attr("RuntimeInvisibleAnnotations", &field_ria);

    let mut rita = Vec::new();
    rita.extend_from_slice(&1u16.to_be_bytes()); // num_annotations = 1
    rita.push(0x13); // target_type = 0x13 (FIELD -> Empty)
    rita.push(1); // target_path length = 1
    rita.push(0); // path_kind = 0 (DeeperArray)
    rita.push(0); // type_argument_index = 0
    rita.extend_from_slice(&encode_annotation(nullable_desc, &[]));
    let field_rita_attr = b.attr("RuntimeInvisibleTypeAnnotations", &rita);

    b.add_field(
        0x0001,
        "arr",
        "[Ljava/lang/String;",
        vec![field_ria_attr, field_rita_attr],
    );

    let stub = parse_class_from_bytes(&b.build()).expect("valid array-nullability class");
    assert_eq!(
        stub.nullability_scope_annotations,
        vec![SmolStr::new("org.jspecify.annotations.NullMarked")]
    );
    let arr_field = stub.members.iter().find(|m| m.name == "arr").expect("arr");
    assert!(
        arr_field.type_annotations.is_empty(),
        "element-targeted @Nullable must not attach to the array type itself"
    );
    assert_eq!(arr_field.nullability, MemberNullability::Unknown);
}

#[test]
fn signature_grammar_covers_throws_wildcards_primitives_and_deep_nesting() {
    // 1. All 8 primitives + happy-path throws clauses (class and type variable).
    let (tp, params, ret, throws) =
        parse_method_signature("<E:Ljava/lang/Exception;>(BCDFIJSZ)V^Ljava/io/IOException;^TE;")
            .expect("valid method signature");
    assert_eq!(tp.len(), 1);
    assert_eq!(
        params,
        vec![
            TypeRef::simple("byte"),
            TypeRef::simple("char"),
            TypeRef::simple("double"),
            TypeRef::simple("float"),
            TypeRef::simple("int"),
            TypeRef::simple("long"),
            TypeRef::simple("short"),
            TypeRef::simple("boolean"),
        ]
    );
    assert_eq!(ret, TypeRef::simple("void"));
    assert_eq!(
        throws,
        vec![
            TypeRef::simple("java.io.IOException"),
            TypeRef::TypeVariable(SmolStr::new("E")),
        ]
    );

    // 2. Upper-bounded `+` wildcard and 3-level nested class `Outer<T>.Mid.Inner<U>`.
    let upper = parse_field_signature("LA<+Ljava/lang/Number;>;").expect("upper wildcard");
    assert_eq!(
        upper,
        TypeRef::generic(
            "A",
            vec![TypeArg::Wildcard {
                bound: Some(TypeRef::simple("java.lang.Number")),
            }]
        )
    );
    let nested = parse_field_signature("Lp/Outer<TT;>.Mid.Inner<TU;>;").expect("3-level nested");
    assert_eq!(
        nested,
        TypeRef::inner(
            "p.Outer$Mid$Inner",
            vec![TypeArg::Type(TypeRef::TypeVariable(SmolStr::new("U")))],
            Some(TypeRef::inner(
                "p.Outer$Mid",
                Vec::new(),
                Some(TypeRef::generic(
                    "p.Outer",
                    vec![TypeArg::Type(TypeRef::TypeVariable(SmolStr::new("T")))],
                )),
            )),
        )
    );

    // 3. Interface-only bound `<T::LBar;>`, empty bound `<U:>`, and multiple interfaces.
    let (ctp, super_ty, ifaces) =
        parse_class_signature("<T::LBar;U:>Ljava/lang/Object;LI1;LI2;").expect("class sig");
    assert_eq!(ctp.len(), 2);
    assert_eq!(ctp[0].bounds, vec![TypeRef::simple("Bar")]);
    assert!(ctp[1].bounds.is_empty());
    assert_eq!(super_ty, TypeRef::simple("java.lang.Object"));
    assert_eq!(ifaces, vec![TypeRef::simple("I1"), TypeRef::simple("I2")]);

    // 4. Error paths: unexpected char after type args and EOF before `;`.
    assert!(matches!(
        parse_field_signature("LA<TT;>X;"),
        Err(SignatureError::ExpectedChar(';'))
    ));
    assert!(matches!(
        parse_field_signature("LA"),
        Err(SignatureError::UnexpectedEnd)
    ));
}
