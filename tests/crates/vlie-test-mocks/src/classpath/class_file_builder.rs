// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Synthetic JVM `.class` file assembler shared across bytecode unit tests.

use std::collections::BTreeMap;

/// Common JVM access flags used when building synthetic `.class` files.
pub const ACC_PUBLIC: u16 = 0x0001;
pub const ACC_PRIVATE: u16 = 0x0002;
pub const ACC_PROTECTED: u16 = 0x0004;
pub const ACC_STATIC: u16 = 0x0008;
pub const ACC_FINAL: u16 = 0x0010;
pub const ACC_SUPER: u16 = 0x0020;
pub const ACC_VARARGS: u16 = 0x0080;
pub const ACC_INTERFACE: u16 = 0x0200;
pub const ACC_ABSTRACT: u16 = 0x0400;
pub const ACC_SYNTHETIC: u16 = 0x1000;
pub const ACC_ANNOTATION: u16 = 0x2000;
pub const ACC_ENUM: u16 = 0x4000;

/// JVMS `target_type` values for `Runtime*TypeAnnotations`.
pub const TARGET_FIELD: u8 = 0x13;
pub const TARGET_METHOD_RETURN: u8 = 0x14;
pub const TARGET_FORMAL_PARAM: u8 = 0x16;

/// JVMS `type_path_kind` values.
pub const PATH_DEEPER_ARRAY: u8 = 0;
pub const PATH_DEEPER_NESTED: u8 = 1;
pub const PATH_WILDCARD_BOUND: u8 = 2;
pub const PATH_TYPE_ARG: u8 = 3;

/// Whether an annotation is encoded in `RuntimeVisible*` or `RuntimeInvisible*`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum AnnRetention {
    Visible,
    Invisible,
}

/// An annotation element value supported by [`ClassFileBuilder`].
#[derive(Copy, Clone, Debug)]
pub enum AnnValue<'a> {
    Enum(&'a str, &'a str),
    Int(i32),
    Str(&'a str),
    IntArray(&'a [i32]),
    StrArray(&'a [&'a str]),
}

/// Annotation specification for class, field, method, parameter, or type use.
#[derive(Copy, Clone, Debug)]
pub struct AnnSpec<'a> {
    pub descriptor: &'a str,
    pub values: &'a [(&'a str, AnnValue<'a>)],
    pub retention: AnnRetention,
}

impl<'a> AnnSpec<'a> {
    /// Runtime-visible marker annotation with no elements.
    pub const fn vis(descriptor: &'a str) -> Self {
        Self {
            descriptor,
            values: &[],
            retention: AnnRetention::Visible,
        }
    }

    /// Runtime-invisible marker annotation with no elements.
    pub const fn invis(descriptor: &'a str) -> Self {
        Self {
            descriptor,
            values: &[],
            retention: AnnRetention::Invisible,
        }
    }

    /// Runtime-visible annotation with element values.
    pub const fn vis_values(descriptor: &'a str, values: &'a [(&'a str, AnnValue<'a>)]) -> Self {
        Self {
            descriptor,
            values,
            retention: AnnRetention::Visible,
        }
    }

    /// Runtime-invisible annotation with element values.
    pub const fn invis_values(descriptor: &'a str, values: &'a [(&'a str, AnnValue<'a>)]) -> Self {
        Self {
            descriptor,
            values,
            retention: AnnRetention::Invisible,
        }
    }
}

/// Type-use annotation specification for fields, return types, and formal parameters.
#[derive(Copy, Clone, Debug)]
pub struct TypeAnnSpec<'a> {
    pub target_type: u8,
    pub formal_param_index: Option<u8>,
    pub target_path: &'a [(u8, u8)],
    pub ann: AnnSpec<'a>,
}

impl<'a> TypeAnnSpec<'a> {
    /// Type annotation on a field type.
    pub const fn field(path: &'a [(u8, u8)], ann: AnnSpec<'a>) -> Self {
        Self {
            target_type: TARGET_FIELD,
            formal_param_index: None,
            target_path: path,
            ann,
        }
    }

    /// Type annotation on a method return type.
    pub const fn ret(path: &'a [(u8, u8)], ann: AnnSpec<'a>) -> Self {
        Self {
            target_type: TARGET_METHOD_RETURN,
            formal_param_index: None,
            target_path: path,
            ann,
        }
    }

    /// Type annotation on formal parameter `index`.
    pub const fn param(index: u8, path: &'a [(u8, u8)], ann: AnnSpec<'a>) -> Self {
        Self {
            target_type: TARGET_FORMAL_PARAM,
            formal_param_index: Some(index),
            target_path: path,
            ann,
        }
    }
}

/// Entry for the `InnerClasses` class attribute.
#[derive(Copy, Clone, Debug)]
pub struct InnerClassSpec<'a> {
    pub inner: &'a str,
    pub outer: &'a str,
    pub simple: &'a str,
    pub access: u16,
}

/// Field specification for [`ClassFileBuilder`].
#[derive(Copy, Clone, Debug)]
pub struct FieldSpec<'a> {
    pub access: u16,
    pub name: &'a str,
    pub descriptor: &'a str,
    pub signature: Option<&'a str>,
    pub annotations: &'a [AnnSpec<'a>],
    pub type_annotations: &'a [TypeAnnSpec<'a>],
}

impl<'a> FieldSpec<'a> {
    /// Creates a `public` field with no attributes.
    pub const fn new(name: &'a str, descriptor: &'a str) -> Self {
        Self {
            access: ACC_PUBLIC,
            name,
            descriptor,
            signature: None,
            annotations: &[],
            type_annotations: &[],
        }
    }

    pub const fn access(mut self, access: u16) -> Self {
        self.access = access;
        self
    }

    pub const fn sig(mut self, signature: &'a str) -> Self {
        self.signature = Some(signature);
        self
    }

    pub const fn anns(mut self, annotations: &'a [AnnSpec<'a>]) -> Self {
        self.annotations = annotations;
        self
    }

    pub const fn type_anns(mut self, type_annotations: &'a [TypeAnnSpec<'a>]) -> Self {
        self.type_annotations = type_annotations;
        self
    }
}

/// Method specification for [`ClassFileBuilder`].
#[derive(Copy, Clone, Debug)]
pub struct MethodSpec<'a> {
    pub access: u16,
    pub name: &'a str,
    pub descriptor: &'a str,
    pub signature: Option<&'a str>,
    pub exceptions: &'a [&'a str],
    pub annotations: &'a [AnnSpec<'a>],
    pub param_annotations: &'a [&'a [AnnSpec<'a>]],
    pub type_annotations: &'a [TypeAnnSpec<'a>],
    pub deprecated: bool,
}

impl<'a> MethodSpec<'a> {
    /// Creates a `public` method with no attributes.
    pub const fn new(name: &'a str, descriptor: &'a str) -> Self {
        Self {
            access: ACC_PUBLIC,
            name,
            descriptor,
            signature: None,
            exceptions: &[],
            annotations: &[],
            param_annotations: &[],
            type_annotations: &[],
            deprecated: false,
        }
    }

    pub const fn access(mut self, access: u16) -> Self {
        self.access = access;
        self
    }

    pub const fn sig(mut self, signature: &'a str) -> Self {
        self.signature = Some(signature);
        self
    }

    pub const fn exceptions(mut self, exceptions: &'a [&'a str]) -> Self {
        self.exceptions = exceptions;
        self
    }

    pub const fn anns(mut self, annotations: &'a [AnnSpec<'a>]) -> Self {
        self.annotations = annotations;
        self
    }

    pub const fn param_anns(mut self, param_annotations: &'a [&'a [AnnSpec<'a>]]) -> Self {
        self.param_annotations = param_annotations;
        self
    }

    pub const fn type_anns(mut self, type_annotations: &'a [TypeAnnSpec<'a>]) -> Self {
        self.type_annotations = type_annotations;
        self
    }

    pub const fn deprecated(mut self) -> Self {
        self.deprecated = true;
        self
    }
}

/// Top-level class specification for [`ClassFileBuilder`].
#[derive(Copy, Clone, Debug)]
pub struct ClassSpec<'a> {
    pub major: u16,
    pub access: u16,
    pub this_internal: &'a str,
    pub super_internal: Option<&'a str>,
    pub interfaces: &'a [&'a str],
    pub signature: Option<&'a str>,
    pub permitted_subclasses: &'a [&'a str],
    pub inner_classes: &'a [InnerClassSpec<'a>],
    pub annotations: &'a [AnnSpec<'a>],
    pub fields: &'a [FieldSpec<'a>],
    pub methods: &'a [MethodSpec<'a>],
    pub deprecated: bool,
}

impl<'a> ClassSpec<'a> {
    /// Creates a `public` Java 17 class extending `java/lang/Object`.
    pub const fn new(this_internal: &'a str) -> Self {
        Self {
            major: 61,
            access: ACC_PUBLIC | ACC_SUPER,
            this_internal,
            super_internal: Some("java/lang/Object"),
            interfaces: &[],
            signature: None,
            permitted_subclasses: &[],
            inner_classes: &[],
            annotations: &[],
            fields: &[],
            methods: &[],
            deprecated: false,
        }
    }

    pub const fn major(mut self, major: u16) -> Self {
        self.major = major;
        self
    }

    pub const fn access(mut self, access: u16) -> Self {
        self.access = access;
        self
    }

    pub const fn super_class(mut self, super_internal: &'a str) -> Self {
        self.super_internal = Some(super_internal);
        self
    }

    pub const fn no_super(mut self) -> Self {
        self.super_internal = None;
        self
    }

    pub const fn interfaces(mut self, interfaces: &'a [&'a str]) -> Self {
        self.interfaces = interfaces;
        self
    }

    pub const fn sig(mut self, signature: &'a str) -> Self {
        self.signature = Some(signature);
        self
    }

    pub const fn permitted(mut self, permitted_subclasses: &'a [&'a str]) -> Self {
        self.permitted_subclasses = permitted_subclasses;
        self
    }

    pub const fn inner_classes(mut self, inner_classes: &'a [InnerClassSpec<'a>]) -> Self {
        self.inner_classes = inner_classes;
        self
    }

    pub const fn anns(mut self, annotations: &'a [AnnSpec<'a>]) -> Self {
        self.annotations = annotations;
        self
    }

    pub const fn fields(mut self, fields: &'a [FieldSpec<'a>]) -> Self {
        self.fields = fields;
        self
    }

    pub const fn methods(mut self, methods: &'a [MethodSpec<'a>]) -> Self {
        self.methods = methods;
        self
    }

    pub const fn deprecated(mut self) -> Self {
        self.deprecated = true;
        self
    }
}

/// Synthetic JVM `.class` file assembler shared across bytecode unit tests.
#[derive(Default)]
pub struct ClassFileBuilder {
    cp_entries: Vec<Vec<u8>>,
    utf8_map: BTreeMap<String, u16>,
    class_map: BTreeMap<String, u16>,
    int_map: BTreeMap<i32, u16>,
}

impl ClassFileBuilder {
    /// Creates an empty builder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Assembles a single [`ClassSpec`] into `.class` bytes.
    pub fn build(spec: &ClassSpec<'_>) -> Vec<u8> {
        Self::new().assemble(spec)
    }

    fn utf8(&mut self, s: &str) -> u16 {
        if let Some(&idx) = self.utf8_map.get(s) {
            return idx;
        }
        let mut entry = Vec::with_capacity(3 + s.len());
        entry.push(1);
        entry.extend((s.len() as u16).to_be_bytes());
        entry.extend_from_slice(s.as_bytes());
        self.cp_entries.push(entry);
        let idx = self.cp_entries.len() as u16;
        self.utf8_map.insert(s.to_owned(), idx);
        idx
    }

    fn int_info(&mut self, value: i32) -> u16 {
        if let Some(&idx) = self.int_map.get(&value) {
            return idx;
        }
        let mut entry = Vec::with_capacity(5);
        entry.push(3);
        entry.extend(value.to_be_bytes());
        self.cp_entries.push(entry);
        let idx = self.cp_entries.len() as u16;
        self.int_map.insert(value, idx);
        idx
    }

    fn class_info(&mut self, internal: &str) -> u16 {
        if let Some(&idx) = self.class_map.get(internal) {
            return idx;
        }
        let name_idx = self.utf8(internal);
        let mut entry = Vec::with_capacity(3);
        entry.push(7);
        entry.extend(name_idx.to_be_bytes());
        self.cp_entries.push(entry);
        let idx = self.cp_entries.len() as u16;
        self.class_map.insert(internal.to_owned(), idx);
        idx
    }

    fn encode_ann_value(&mut self, value: AnnValue<'_>, out: &mut Vec<u8>) {
        match value {
            AnnValue::Enum(type_desc, const_name) => {
                let type_idx = self.utf8(type_desc);
                let const_idx = self.utf8(const_name);
                out.push(b'e');
                out.extend(type_idx.to_be_bytes());
                out.extend(const_idx.to_be_bytes());
            }
            AnnValue::Int(v) => {
                let idx = self.int_info(v);
                out.push(b'I');
                out.extend(idx.to_be_bytes());
            }
            AnnValue::Str(s) => {
                let idx = self.utf8(s);
                out.push(b's');
                out.extend(idx.to_be_bytes());
            }
            AnnValue::IntArray(ints) => {
                out.push(b'[');
                out.extend((ints.len() as u16).to_be_bytes());
                for &v in ints {
                    let idx = self.int_info(v);
                    out.push(b'I');
                    out.extend(idx.to_be_bytes());
                }
            }
            AnnValue::StrArray(strs) => {
                out.push(b'[');
                out.extend((strs.len() as u16).to_be_bytes());
                for &s in strs {
                    let idx = self.utf8(s);
                    out.push(b's');
                    out.extend(idx.to_be_bytes());
                }
            }
        }
    }

    fn encode_ann(&mut self, ann: AnnSpec<'_>, out: &mut Vec<u8>) {
        let type_idx = self.utf8(ann.descriptor);
        out.extend(type_idx.to_be_bytes());
        out.extend((ann.values.len() as u16).to_be_bytes());
        for &(name, val) in ann.values {
            let name_idx = self.utf8(name);
            out.extend(name_idx.to_be_bytes());
            self.encode_ann_value(val, out);
        }
    }

    fn push_attr(&mut self, attrs: &mut Vec<Vec<u8>>, name: &str, payload: &[u8]) {
        let name_idx = self.utf8(name);
        let mut attr = Vec::with_capacity(6 + payload.len());
        attr.extend(name_idx.to_be_bytes());
        attr.extend((payload.len() as u32).to_be_bytes());
        attr.extend_from_slice(payload);
        attrs.push(attr);
    }

    fn push_ann_attrs(&mut self, attrs: &mut Vec<Vec<u8>>, anns: &[AnnSpec<'_>]) {
        for (retention, attr_name) in [
            (AnnRetention::Visible, "RuntimeVisibleAnnotations"),
            (AnnRetention::Invisible, "RuntimeInvisibleAnnotations"),
        ] {
            let matching: Vec<AnnSpec<'_>> = anns
                .iter()
                .copied()
                .filter(|a| a.retention == retention)
                .collect();
            if matching.is_empty() {
                continue;
            }
            let mut body = Vec::new();
            body.extend((matching.len() as u16).to_be_bytes());
            for ann in matching {
                self.encode_ann(ann, &mut body);
            }
            self.push_attr(attrs, attr_name, &body);
        }
    }

    fn push_param_ann_attrs(&mut self, attrs: &mut Vec<Vec<u8>>, params: &[&[AnnSpec<'_>]]) {
        if params.is_empty() {
            return;
        }
        for (retention, attr_name) in [
            (AnnRetention::Visible, "RuntimeVisibleParameterAnnotations"),
            (
                AnnRetention::Invisible,
                "RuntimeInvisibleParameterAnnotations",
            ),
        ] {
            let has_any = params
                .iter()
                .any(|ps| ps.iter().any(|a| a.retention == retention));
            if !has_any {
                continue;
            }
            let mut body = Vec::new();
            body.push(params.len() as u8);
            for ps in params {
                let matching: Vec<AnnSpec<'_>> = ps
                    .iter()
                    .copied()
                    .filter(|a| a.retention == retention)
                    .collect();
                body.extend((matching.len() as u16).to_be_bytes());
                for ann in matching {
                    self.encode_ann(ann, &mut body);
                }
            }
            self.push_attr(attrs, attr_name, &body);
        }
    }

    fn push_type_ann_attrs(&mut self, attrs: &mut Vec<Vec<u8>>, type_anns: &[TypeAnnSpec<'_>]) {
        for (retention, attr_name) in [
            (AnnRetention::Visible, "RuntimeVisibleTypeAnnotations"),
            (AnnRetention::Invisible, "RuntimeInvisibleTypeAnnotations"),
        ] {
            let matching: Vec<TypeAnnSpec<'_>> = type_anns
                .iter()
                .copied()
                .filter(|ta| ta.ann.retention == retention)
                .collect();
            if matching.is_empty() {
                continue;
            }
            let mut body = Vec::new();
            body.extend((matching.len() as u16).to_be_bytes());
            for ta in matching {
                body.push(ta.target_type);
                if let Some(idx) = ta.formal_param_index {
                    body.push(idx);
                }
                body.push(ta.target_path.len() as u8);
                for &(kind, arg_idx) in ta.target_path {
                    body.push(kind);
                    body.push(arg_idx);
                }
                self.encode_ann(ta.ann, &mut body);
            }
            self.push_attr(attrs, attr_name, &body);
        }
    }

    /// Assembles `spec` into JVM bytecode bytes.
    pub fn assemble(mut self, spec: &ClassSpec<'_>) -> Vec<u8> {
        let this_idx = self.class_info(spec.this_internal);
        let super_idx = spec.super_internal.map_or(0, |s| self.class_info(s));
        let iface_indices: Vec<u16> = spec
            .interfaces
            .iter()
            .map(|iface| self.class_info(iface))
            .collect();

        let mut encoded_fields = Vec::new();
        for f in spec.fields {
            let name_idx = self.utf8(f.name);
            let desc_idx = self.utf8(f.descriptor);
            let mut f_attrs = Vec::new();
            if let Some(sig) = f.signature {
                let sig_idx = self.utf8(sig);
                self.push_attr(&mut f_attrs, "Signature", &sig_idx.to_be_bytes());
            }
            self.push_ann_attrs(&mut f_attrs, f.annotations);
            self.push_type_ann_attrs(&mut f_attrs, f.type_annotations);
            encoded_fields.push((f.access, name_idx, desc_idx, f_attrs));
        }

        let mut encoded_methods = Vec::new();
        for m in spec.methods {
            let name_idx = self.utf8(m.name);
            let desc_idx = self.utf8(m.descriptor);
            let mut m_attrs = Vec::new();
            if let Some(sig) = m.signature {
                let sig_idx = self.utf8(sig);
                self.push_attr(&mut m_attrs, "Signature", &sig_idx.to_be_bytes());
            }
            if !m.exceptions.is_empty() {
                let mut payload = Vec::with_capacity(2 + 2 * m.exceptions.len());
                payload.extend((m.exceptions.len() as u16).to_be_bytes());
                for &ex in m.exceptions {
                    let ex_idx = self.class_info(ex);
                    payload.extend(ex_idx.to_be_bytes());
                }
                self.push_attr(&mut m_attrs, "Exceptions", &payload);
            }
            if m.deprecated {
                self.push_attr(&mut m_attrs, "Deprecated", &[]);
            }
            self.push_ann_attrs(&mut m_attrs, m.annotations);
            self.push_param_ann_attrs(&mut m_attrs, m.param_annotations);
            self.push_type_ann_attrs(&mut m_attrs, m.type_annotations);
            encoded_methods.push((m.access, name_idx, desc_idx, m_attrs));
        }

        let mut class_attrs = Vec::new();
        if let Some(sig) = spec.signature {
            let sig_idx = self.utf8(sig);
            self.push_attr(&mut class_attrs, "Signature", &sig_idx.to_be_bytes());
        }
        if spec.deprecated {
            self.push_attr(&mut class_attrs, "Deprecated", &[]);
        }
        if !spec.permitted_subclasses.is_empty() {
            let mut payload = Vec::with_capacity(2 + 2 * spec.permitted_subclasses.len());
            payload.extend((spec.permitted_subclasses.len() as u16).to_be_bytes());
            for &sub in spec.permitted_subclasses {
                let sub_idx = self.class_info(sub);
                payload.extend(sub_idx.to_be_bytes());
            }
            self.push_attr(&mut class_attrs, "PermittedSubclasses", &payload);
        }
        if !spec.inner_classes.is_empty() {
            let mut payload = Vec::with_capacity(2 + 8 * spec.inner_classes.len());
            payload.extend((spec.inner_classes.len() as u16).to_be_bytes());
            for ic in spec.inner_classes {
                let inner_idx = self.class_info(ic.inner);
                let outer_idx = if ic.outer.is_empty() {
                    0
                } else {
                    self.class_info(ic.outer)
                };
                let simple_idx = if ic.simple.is_empty() {
                    0
                } else {
                    self.utf8(ic.simple)
                };
                payload.extend(inner_idx.to_be_bytes());
                payload.extend(outer_idx.to_be_bytes());
                payload.extend(simple_idx.to_be_bytes());
                payload.extend(ic.access.to_be_bytes());
            }
            self.push_attr(&mut class_attrs, "InnerClasses", &payload);
        }
        self.push_ann_attrs(&mut class_attrs, spec.annotations);

        let mut out = Vec::new();
        out.extend([0xCA, 0xFE, 0xBA, 0xBE, 0, 0]);
        out.extend(spec.major.to_be_bytes());
        out.extend(((self.cp_entries.len() + 1) as u16).to_be_bytes());
        for entry in &self.cp_entries {
            out.extend_from_slice(entry);
        }
        out.extend(spec.access.to_be_bytes());
        out.extend(this_idx.to_be_bytes());
        out.extend(super_idx.to_be_bytes());
        out.extend((iface_indices.len() as u16).to_be_bytes());
        for idx in iface_indices {
            out.extend(idx.to_be_bytes());
        }
        out.extend((encoded_fields.len() as u16).to_be_bytes());
        for (access, name_idx, desc_idx, attrs) in encoded_fields {
            out.extend(access.to_be_bytes());
            out.extend(name_idx.to_be_bytes());
            out.extend(desc_idx.to_be_bytes());
            out.extend((attrs.len() as u16).to_be_bytes());
            for a in attrs {
                out.extend_from_slice(&a);
            }
        }
        out.extend((encoded_methods.len() as u16).to_be_bytes());
        for (access, name_idx, desc_idx, attrs) in encoded_methods {
            out.extend(access.to_be_bytes());
            out.extend(name_idx.to_be_bytes());
            out.extend(desc_idx.to_be_bytes());
            out.extend((attrs.len() as u16).to_be_bytes());
            for a in attrs {
                out.extend_from_slice(&a);
            }
        }
        out.extend((class_attrs.len() as u16).to_be_bytes());
        for a in class_attrs {
            out.extend_from_slice(&a);
        }
        out
    }
}
