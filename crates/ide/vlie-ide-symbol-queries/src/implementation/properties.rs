// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How Kotlin properties relate to one another and to Java accessors.

use vlie_binary_declarations::kotlin_model::KotlinMemberInfo;

use super::functions::declared_item;
use super::relation::member_name;
use super::signatures::{ClassReader, Match, Stated, both};
use super::*;

struct PropertySignature {
    name: smol_str::SmolStr,
    /// The types of the context parameters.
    context: Vec<vlie_item_tree::TypeRef>,
    receiver: Option<vlie_item_tree::TypeRef>,
    ty: Option<vlie_item_tree::TypeRef>,
    mutable: bool,
}

/// The declaration of the property `member` in source.
fn property_item(db: &dyn Db, member: MemberId<'_>) -> Option<vlie_item_tree::PropertyItem> {
    match declared_item(db, member)? {
        MemberItem::Property(property) => Some(property),
        _ => None,
    }
}

fn property_signature(
    db: &dyn Db,
    view: vlie_declaration_index::ClassViewKey<'_>,
    member: MemberId<'_>,
) -> Option<PropertySignature> {
    if let Some(p) = property_item(db, member) {
        return Some(PropertySignature {
            name: p.name.as_str().into(),
            context: p
                .context_params
                .iter()
                .map(|p| p.type_ref.clone())
                .collect(),
            receiver: p.receiver_type,
            ty: p.type_ref,
            mutable: p.is_var && p.setter_visibility != Some(Visibility::Private),
        });
    }
    let decl = type_decl(db, view, member.owner);
    let p = decl.member(db, member.index)?;
    let MemberDeclKind::Property {
        is_var,
        receiver_type_index,
        ..
    } = p.kind
    else {
        return None;
    };
    let receiver = if receiver_type_index.is_some() {
        Some(decl.kotlin_receiver_type(member.index)?)
    } else {
        None
    };
    let context = match decl.kotlin_member(member.index) {
        Some(KotlinMemberInfo::Property(info)) => info
            .context_receivers
            .iter()
            .chain(info.context_parameters.iter().map(|p| &p.ty))
            .map(vlie_declaration_types::kotlin_metadata_type_ref)
            .collect(),
        _ => Vec::new(),
    };
    Some(PropertySignature {
        name: p.name.as_str().into(),
        context,
        receiver,
        ty: decl
            .kotlin_return_type(member.index)
            .or_else(|| decl.member_type_ref(db, member.index)),
        mutable: is_var && p.setter_visibility != Some(Visibility::Private),
    })
}

/// Finds the members of related classes that share a property or an accessor
/// with one symbol, under the name it has or one it would take. The symbol's
/// signature is read once.
pub(super) struct PropertyMatcher<'a, 'db> {
    reader: &'a ClassReader<'db>,
    symbol: DefKind<'db>,
    name: &'a str,
    /// The symbol's own signature, when it is a property with one.
    signature: Option<PropertySignature>,
}

impl<'a, 'db> PropertyMatcher<'a, 'db> {
    pub(super) fn new(reader: &'a ClassReader<'db>, symbol: DefKind<'db>, name: &'a str) -> Self {
        let ClassReader { db, view, .. } = *reader;
        let signature = match symbol {
            DefKind::Property(property) => property_signature(db, view, property),
            _ => None,
        };
        Self {
            reader,
            symbol,
            name,
            signature,
        }
    }

    /// How `candidate` and the symbol relate, by the property or the accessor
    /// they share.
    pub(super) fn matches(&self, candidate: DefKind<'db>) -> Match {
        let Self { reader, name, .. } = *self;
        let ClassReader { db, view, .. } = *reader;
        let own = self.signature.as_ref();
        let found = match (candidate, self.symbol) {
            (DefKind::Property(candidate), DefKind::Property(symbol)) => {
                let theirs = property_signature(db, view, candidate);
                theirs.zip(own).and_then(|(theirs, own)| {
                    (theirs.name == name)
                        .then(|| one_property(reader, (candidate, &theirs), (symbol, own)))
                })
            }
            (DefKind::Property(property), DefKind::Function(method)) => {
                property_signature(db, view, property).map(|signature| {
                    let property = (property, signature.name.as_str(), &signature);
                    accessor(reader, property, (method, name))
                })
            }
            (DefKind::Function(method), DefKind::Property(property)) => own
                .zip(member_name(db, view, method))
                .map(|(signature, method_name)| {
                    accessor(reader, (property, name, signature), (method, &method_name))
                }),
            _ => None,
        };
        found.unwrap_or(Match::Overloads)
    }
}

/// The names of the type variables that the Kotlin property `property`
/// declares for its receiver.
pub(super) fn own_variables(db: &dyn Db, property: MemberId<'_>) -> Vec<String> {
    let item = property_item(db, property);
    item.iter()
        .flat_map(|item| &item.type_params)
        .map(|variable| variable.name.as_str().to_owned())
        .collect()
}

/// How two properties of one name relate, each given with its declaration:
/// only their context parameters and receivers tell them apart.
fn one_property<'db>(
    reader: &ClassReader<'db>,
    (left, l): (MemberId<'db>, &PropertySignature),
    (right, r): (MemberId<'db>, &PropertySignature),
) -> Match {
    let one_shape =
        l.context.len() == r.context.len() && l.receiver.is_some() == r.receiver.is_some();
    let same = l
        .context
        .iter()
        .chain(&l.receiver)
        .zip(r.context.iter().chain(&r.receiver))
        .map(|(l, r)| reader.same_receiver((left, l), (right, r)))
        .fold(Some(one_shape), both);
    match same {
        Some(true) => Match::Overrides,
        Some(false) => Match::Overloads,
        None => Match::Unknown,
    }
}

/// The JVM projection supplies the erased setter parameter's written type
/// for source properties, including Kotlin arrays and value types.
fn projected_setter_type(
    db: &dyn Db,
    property: MemberId<'_>,
    name: &str,
) -> Option<vlie_item_tree::TypeRef> {
    let DeclOrigin::Source(file) = property.owner.origin(db) else {
        return None;
    };
    let projection =
        vlie_declarations_kotlin::jvm_projection::jvm_projection(db, db.lookup_file(file)?);
    let loc = vlie_declaration_index::locate_class_path(
        &projection.tree,
        &property.owner.fqn(db).class_path,
    )?;
    let class = vlie_declaration_index::navigate_class_item(&projection.tree, &loc)?;
    let setter = vlie_item_tree::jvm_names::setter_name(name);
    class.members.iter().enumerate().find_map(|(i, item)| {
        let MemberItem::Method(method) = item else {
            return None;
        };
        let [.., param] = method.params.as_ref() else {
            return None;
        };
        let origin = projection.kotlin_decl(&loc, i as u32);
        if method.name.as_str() != setter
            || origin.loc != loc
            || origin.member_index != Some(property.index)
        {
            return None;
        }
        (!matches!(param.type_ref, vlie_item_tree::TypeRef::Error)).then(|| param.type_ref.clone())
    })
}

/// How the Java method `method` relates to the accessors of a Kotlin property,
/// each member under the name given with it. An accessor takes the context
/// parameters and the receiver of the property first.
fn accessor<'db>(
    reader: &ClassReader<'db>,
    (property, name, signature): (MemberId<'db>, &str, &PropertySignature),
    (method, method_name): (MemberId<'db>, &str),
) -> Match {
    let ClassReader { db, view, .. } = *reader;
    if crate::spelling::declared_in_kotlin(db, method.owner) {
        return Match::Overloads;
    }
    let params = param_type_refs(db, view, method.owner, method.index);
    let leading = signature.context.iter().chain(&signature.receiver);
    let mut types: Vec<_> = leading.map(Stated::Written).collect();
    let written;
    if signature.mutable && method_name == vlie_item_tree::jvm_names::setter_name(name) {
        if params.len() != types.len() + 1 {
            return Match::Overloads;
        }
        written =
            projected_setter_type(db, property, &signature.name).or_else(|| signature.ty.clone());
        types.push(match &written {
            Some(ty) => Stated::Written(ty),
            None => match inferred_property_type(db, property) {
                Some(ty) => Stated::Inferred(ty),
                None => return Match::Unknown,
            },
        });
    } else if method_name != vlie_item_tree::jvm_names::getter_name(name) {
        return Match::Overloads;
    }
    reader.accessor((method, &params), (property, &types))
}
