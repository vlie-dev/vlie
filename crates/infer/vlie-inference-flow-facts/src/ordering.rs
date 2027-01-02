// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Deterministic ordering of flow places.

use vlie_hir_queries::{FunctionLoc, ParameterlessLambda};
use vlie_salsa::{Db, TypeId};

fn cmp_inner_class(a: vlie_salsa::InnerClass, b: vlie_salsa::InnerClass) -> std::cmp::Ordering {
    use vlie_salsa::InnerClass;
    let key = |c| match c {
        InnerClass::Anonymous(index) => (0_u8, index),
        InnerClass::Local(index) => (1_u8, index),
    };
    key(a).cmp(&key(b))
}

fn cmp_inner_member(a: vlie_salsa::InnerMember, b: vlie_salsa::InnerMember) -> std::cmp::Ordering {
    use vlie_salsa::InnerMember;
    let key = |m| match m {
        InnerMember::Method(index) => (0_u8, index, false),
        InnerMember::Field(index) => (1_u8, index, false),
        InnerMember::Initializer(index) => (2_u8, index, false),
        InnerMember::DefaultConstructor => (3_u8, 0, false),
        InnerMember::ClassInit => (4_u8, 0, false),
        InnerMember::Property(index) => (5_u8, index, false),
        InnerMember::Accessor { property, setter } => (6_u8, property, setter),
        InnerMember::Annotations => (7_u8, 0, false),
    };
    key(a).cmp(&key(b))
}

fn cmp_inner_steps(a: &[vlie_salsa::InnerStep], b: &[vlie_salsa::InnerStep]) -> std::cmp::Ordering {
    for (&x, &y) in a.iter().zip(b.iter()) {
        let ord =
            cmp_inner_class(x.class, y.class).then_with(|| cmp_inner_member(x.member, y.member));
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

fn cmp_annotated(a: vlie_salsa::Annotated, b: vlie_salsa::Annotated) -> std::cmp::Ordering {
    use vlie_salsa::Annotated;
    let key = |ann| match ann {
        Annotated::Member(index) => (0_u8, index),
        Annotated::RecordComponents => (1_u8, 0),
        Annotated::Package => (2_u8, 0),
    };
    key(a).cmp(&key(b))
}

fn cmp_body_owner(a: vlie_salsa::BodyOwner, b: vlie_salsa::BodyOwner) -> std::cmp::Ordering {
    use vlie_salsa::BodyOwner;
    let tag = |owner| match owner {
        BodyOwner::Script => 0_u8,
        BodyOwner::Member(_) => 1,
        BodyOwner::DefaultConstructor => 2,
        BodyOwner::Annotations(_) => 3,
        BodyOwner::ClassInit => 4,
        BodyOwner::Accessor { .. } => 5,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (BodyOwner::Member(x), BodyOwner::Member(y)) => x.cmp(&y),
        (BodyOwner::Annotations(x), BodyOwner::Annotations(y)) => cmp_annotated(x, y),
        (
            BodyOwner::Accessor {
                property: p1,
                setter: s1,
            },
            BodyOwner::Accessor {
                property: p2,
                setter: s2,
            },
        ) => p1.cmp(&p2).then_with(|| s1.cmp(&s2)),
        _ => std::cmp::Ordering::Equal,
    })
}

fn cmp_function_loc<'db>(
    db: &'db dyn Db,
    a: FunctionLoc<'db>,
    b: FunctionLoc<'db>,
) -> std::cmp::Ordering {
    if a == b {
        return std::cmp::Ordering::Equal;
    }
    a.file(db)
        .index()
        .cmp(&b.file(db).index())
        .then_with(|| a.item_loc(db).cmp(&b.item_loc(db)))
        .then_with(|| cmp_body_owner(a.owner(db), b.owner(db)))
        .then_with(|| cmp_inner_steps(a.inner(db), b.inner(db)))
}

fn cmp_decl_origin(a: &vlie_salsa::DeclOrigin, b: &vlie_salsa::DeclOrigin) -> std::cmp::Ordering {
    use vlie_salsa::DeclOrigin;
    let tag = |origin: &DeclOrigin| match origin {
        DeclOrigin::Source(_) => 0_u8,
        DeclOrigin::Bytecode => 1,
        DeclOrigin::Anonymous { .. } => 2,
        DeclOrigin::Local { .. } => 3,
        DeclOrigin::MethodTypeParams { .. } => 4,
        DeclOrigin::BytecodeMethodTypeParams { .. } => 5,
        DeclOrigin::InnerMethodTypeParams { .. } => 6,
        DeclOrigin::TypeAliasTypeParams { .. } => 7,
        DeclOrigin::LocalFunctionTypeParams { .. } => 8,
        DeclOrigin::Schema { .. } => 9,
        DeclOrigin::Error => 10,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (DeclOrigin::Source(f1), DeclOrigin::Source(f2)) => f1.index().cmp(&f2.index()),
        (
            DeclOrigin::Anonymous {
                file: f1,
                top_level: t1,
                nesting: n1,
                owner: o1,
                inner: i1,
                anon_index: a1,
            },
            DeclOrigin::Anonymous {
                file: f2,
                top_level: t2,
                nesting: n2,
                owner: o2,
                inner: i2,
                anon_index: a2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| cmp_body_owner(*o1, *o2))
            .then_with(|| cmp_inner_steps(i1, i2))
            .then_with(|| a1.cmp(a2)),
        (
            DeclOrigin::Local {
                file: f1,
                top_level: t1,
                nesting: n1,
                owner: o1,
                inner: i1,
                local_index: l1,
            },
            DeclOrigin::Local {
                file: f2,
                top_level: t2,
                nesting: n2,
                owner: o2,
                inner: i2,
                local_index: l2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| cmp_body_owner(*o1, *o2))
            .then_with(|| cmp_inner_steps(i1, i2))
            .then_with(|| l1.cmp(l2)),
        (
            DeclOrigin::MethodTypeParams {
                file: f1,
                top_level: t1,
                nesting: n1,
                member_index: m1,
            },
            DeclOrigin::MethodTypeParams {
                file: f2,
                top_level: t2,
                nesting: n2,
                member_index: m2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::BytecodeMethodTypeParams {
                jar_index: j1,
                class_path: c1,
                member_index: m1,
            },
            DeclOrigin::BytecodeMethodTypeParams {
                jar_index: j2,
                class_path: c2,
                member_index: m2,
            },
        ) => j1
            .cmp(j2)
            .then_with(|| c1.as_str().cmp(c2.as_str()))
            .then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::InnerMethodTypeParams {
                class_origin: o1,
                member_index: m1,
            },
            DeclOrigin::InnerMethodTypeParams {
                class_origin: o2,
                member_index: m2,
            },
        ) => cmp_decl_origin(o1, o2).then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::TypeAliasTypeParams {
                file: f1,
                top_level: t1,
                nesting: n1,
                member_index: m1,
            },
            DeclOrigin::TypeAliasTypeParams {
                file: f2,
                top_level: t2,
                nesting: n2,
                member_index: m2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| m1.cmp(m2)),
        (
            DeclOrigin::LocalFunctionTypeParams {
                file: f1,
                top_level: t1,
                nesting: n1,
                owner: o1,
                inner: i1,
                binding: b1,
            },
            DeclOrigin::LocalFunctionTypeParams {
                file: f2,
                top_level: t2,
                nesting: n2,
                owner: o2,
                inner: i2,
                binding: b2,
            },
        ) => f1
            .index()
            .cmp(&f2.index())
            .then_with(|| t1.cmp(t2))
            .then_with(|| n1.as_ref().cmp(n2.as_ref()))
            .then_with(|| cmp_body_owner(*o1, *o2))
            .then_with(|| cmp_inner_steps(i1, i2))
            .then_with(|| b1.cmp(b2)),
        (
            DeclOrigin::Schema {
                location: l1,
                columns: c1,
            },
            DeclOrigin::Schema {
                location: l2,
                columns: c2,
            },
        ) => l1
            .file
            .index()
            .cmp(&l2.file.index())
            .then_with(|| l1.top_level.cmp(&l2.top_level))
            .then_with(|| l1.nesting.as_ref().cmp(l2.nesting.as_ref()))
            .then_with(|| cmp_body_owner(l1.owner, l2.owner))
            .then_with(|| cmp_inner_steps(&l1.inner, &l2.inner))
            .then_with(|| l1.call.cmp(&l2.call))
            .then_with(|| c1.as_ref().cmp(c2.as_ref())),
        _ => std::cmp::Ordering::Equal,
    })
}

fn cmp_type_id<'db>(db: &'db dyn Db, a: TypeId<'db>, b: TypeId<'db>) -> std::cmp::Ordering {
    if a == b {
        return std::cmp::Ordering::Equal;
    }
    let fa = a.fqn_ref(db);
    let fb = b.fqn_ref(db);
    fa.package
        .as_str()
        .cmp(fb.package.as_str())
        .then_with(|| fa.class_path.as_ref().cmp(fb.class_path.as_ref()))
        .then_with(|| cmp_decl_origin(a.origin_ref(db), b.origin_ref(db)))
}

fn cmp_property_receiver<'db>(
    db: &'db dyn Db,
    a: &vlie_hir_queries::PropertyReceiver<'db>,
    b: &vlie_hir_queries::PropertyReceiver<'db>,
) -> std::cmp::Ordering {
    use vlie_hir_queries::PropertyReceiver;
    let tag = |receiver: &PropertyReceiver<'db>| match receiver {
        PropertyReceiver::Dispatch(_) => 0_u8,
        PropertyReceiver::Classifier(_) => 1,
        PropertyReceiver::Extension(_) => 2,
        PropertyReceiver::Lambda { .. } => 3,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (PropertyReceiver::Dispatch(t1), PropertyReceiver::Dispatch(t2))
        | (PropertyReceiver::Classifier(t1), PropertyReceiver::Classifier(t2)) => {
            cmp_type_id(db, *t1, *t2)
        }
        (PropertyReceiver::Extension(f1), PropertyReceiver::Extension(f2)) => {
            cmp_function_loc(db, *f1, *f2)
        }
        (
            PropertyReceiver::Lambda {
                owner: o1,
                scope: s1,
            },
            PropertyReceiver::Lambda {
                owner: o2,
                scope: s2,
            },
        ) => cmp_function_loc(db, *o1, *o2)
            .then_with(|| s1.into_raw().into_u32().cmp(&s2.into_raw().into_u32())),
        _ => std::cmp::Ordering::Equal,
    })
}

fn cmp_parameterless_lambda<'db>(
    a: ParameterlessLambda<'db>,
    b: ParameterlessLambda<'db>,
) -> std::cmp::Ordering {
    let key = |it| match it {
        ParameterlessLambda::Own(e) => (0_u8, e.into_raw().into_u32()),
        ParameterlessLambda::Enclosing => (1_u8, 0),
    };
    key(a).cmp(&key(b))
}

fn cmp_narrow_root<'db>(
    db: &'db dyn Db,
    a: &vlie_hir_queries::NarrowRoot<'db>,
    b: &vlie_hir_queries::NarrowRoot<'db>,
) -> std::cmp::Ordering {
    use vlie_hir_queries::NarrowRoot;
    let tag = |root: &NarrowRoot<'db>| match root {
        NarrowRoot::Local(_) => 0_u8,
        NarrowRoot::Captured { .. } => 1,
        NarrowRoot::ImplicitIt(_) => 2,
        NarrowRoot::Property { .. } => 3,
        NarrowRoot::Receiver(_) => 4,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (NarrowRoot::Local(b1), NarrowRoot::Local(b2)) => {
            b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())
        }
        (
            NarrowRoot::Captured {
                owner: o1,
                binding: b1,
            },
            NarrowRoot::Captured {
                owner: o2,
                binding: b2,
            },
        ) => cmp_function_loc(db, *o1, *o2)
            .then_with(|| b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())),
        (NarrowRoot::ImplicitIt(i1), NarrowRoot::ImplicitIt(i2)) => {
            cmp_parameterless_lambda(*i1, *i2)
        }
        (
            NarrowRoot::Property {
                receiver: r1,
                name: n1,
            },
            NarrowRoot::Property {
                receiver: r2,
                name: n2,
            },
        ) => cmp_property_receiver(db, r1, r2).then_with(|| n1.as_str().cmp(n2.as_str())),
        (NarrowRoot::Receiver(r1), NarrowRoot::Receiver(r2)) => cmp_property_receiver(db, r1, r2),
        _ => std::cmp::Ordering::Equal,
    })
}

/// Stable ordering of flow places for published facts and graph updates.
pub fn cmp_narrow_target<'db>(
    db: &'db dyn Db,
    a: &vlie_hir_queries::NarrowTarget<'db>,
    b: &vlie_hir_queries::NarrowTarget<'db>,
) -> std::cmp::Ordering {
    use vlie_hir_queries::NarrowTarget;
    let tag = |target: &NarrowTarget<'db>| match target {
        NarrowTarget::Local(_) => 0_u8,
        NarrowTarget::Captured { .. } => 1,
        NarrowTarget::ImplicitIt(_) => 2,
        NarrowTarget::Property { .. } => 3,
        NarrowTarget::Receiver(_) => 4,
        NarrowTarget::Qualified { .. } => 5,
    };
    tag(a).cmp(&tag(b)).then_with(|| match (a, b) {
        (NarrowTarget::Local(b1), NarrowTarget::Local(b2)) => {
            b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())
        }
        (
            NarrowTarget::Captured {
                owner: o1,
                binding: b1,
            },
            NarrowTarget::Captured {
                owner: o2,
                binding: b2,
            },
        ) => cmp_function_loc(db, *o1, *o2)
            .then_with(|| b1.into_raw().into_u32().cmp(&b2.into_raw().into_u32())),
        (NarrowTarget::ImplicitIt(i1), NarrowTarget::ImplicitIt(i2)) => {
            cmp_parameterless_lambda(*i1, *i2)
        }
        (
            NarrowTarget::Property {
                receiver: r1,
                name: n1,
            },
            NarrowTarget::Property {
                receiver: r2,
                name: n2,
            },
        ) => cmp_property_receiver(db, r1, r2).then_with(|| n1.as_str().cmp(n2.as_str())),
        (NarrowTarget::Receiver(r1), NarrowTarget::Receiver(r2)) => {
            cmp_property_receiver(db, r1, r2)
        }
        (
            NarrowTarget::Qualified {
                root: r1,
                segments: s1,
            },
            NarrowTarget::Qualified {
                root: r2,
                segments: s2,
            },
        ) => cmp_narrow_root(db, r1, r2).then_with(|| s1.as_ref().cmp(s2.as_ref())),
        _ => std::cmp::Ordering::Equal,
    })
}
