// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declaration-scoped Java erasure for merging extension output.

use smol_str::SmolStr;
use std::sync::Arc;
use vlie_declaration_index::declaration_resolver::JavaScopeHead;
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::{ClassItem, MemberItem, Name, ParamItem, PrimitiveType, TypeParam, TypeRef};

use crate::api_model::FileContext;

/// The classes around a merged declaration, outermost first.
#[derive(Clone, Default)]
pub(super) struct ClassScopes {
    path: Vec<Name>,
    parameters: Vec<Box<[TypeParam]>>,
    classifiers: Vec<Vec<Arc<ClassItem>>>,
}

impl ClassScopes {
    pub(super) fn at(file: &FileContext<'_>, loc: &ItemLoc, class: &ClassItem) -> Self {
        let mut scopes = Self::default();
        for outer in file.outer_classes(loc).into_iter().chain([class]) {
            scopes = scopes.nested(outer);
        }
        scopes
    }

    pub(super) fn nested(&self, class: &ClassItem) -> Self {
        let mut scopes = self.clone();
        if let Some(name) = &class.name {
            scopes.path.push(name.clone());
            scopes.parameters.push(class.type_params.clone());
            scopes
                .classifiers
                .push(nested_classes(&class.members).cloned().collect());
        }
        scopes
    }
    /// Include the classes contributed by the whole current output before
    /// comparing members, since Java member types have whole-body scope.
    pub(super) fn with_members<'a>(&self, items: impl Iterator<Item = &'a MemberItem>) -> Self {
        let mut scopes = self.clone();
        if let Some(classes) = scopes.classifiers.last_mut() {
            classes.extend(items.filter_map(|item| match item {
                MemberItem::Nested(class) => Some(Arc::clone(class)),
                _ => None,
            }));
        }
        scopes
    }

    fn declared_id<'db>(
        &self,
        file: &'db FileContext<'_>,
        depth: usize,
        name: &Name,
    ) -> Option<vlie_salsa::TypeId<'db>> {
        self.classifiers[depth - 1]
            .iter()
            .any(|class| class.name.as_ref() == Some(name))
            .then(|| {
                let mut path = self.path[..depth].to_vec();
                path.push(name.clone());
                file.class_id(&path)
            })
    }

    fn declared_class(&self, file: &FileContext<'_>, depth: usize, name: &Name) -> Option<SmolStr> {
        self.declared_id(file, depth, name)
            .map(|id| file.class_name(id))
    }

    /// Look up a qualified member in the currently merged classes, falling
    /// back to the ordinary raw hierarchy at each member selection.
    fn nested_path(&self, file: &FileContext<'_>, canonical: &str, name: &Name) -> Option<SmolStr> {
        for depth in (1..=self.path.len()).rev() {
            if file.path_name(&self.path[..depth]) == canonical {
                return self
                    .declared_class(file, depth, name)
                    .or_else(|| file.raw_nested_class(&self.path[..depth], name));
            }
            let prefix = format!("{}.", file.path_name(&self.path[..depth]));
            if let Some(rest) = canonical.strip_prefix(&prefix) {
                let mut segments = rest.split('.');
                if let Some(first) = segments.next() {
                    for class in self.classifiers[depth - 1]
                        .iter()
                        .filter(|class| class.name.as_ref().is_some_and(|n| n.as_str() == first))
                    {
                        if nested_descendant(class, segments.clone(), name) {
                            return Some(format!("{canonical}.{name}").into());
                        }
                    }
                }
            }
        }
        None
    }
}

fn nested_classes(members: &[MemberItem]) -> impl Iterator<Item = &Arc<ClassItem>> {
    members.iter().filter_map(|member| match member {
        MemberItem::Nested(class) => Some(class),
        _ => None,
    })
}

fn nested_descendant<'a>(
    mut class: &ClassItem,
    segments: impl Iterator<Item = &'a str>,
    name: &Name,
) -> bool {
    for segment in segments {
        let Some(nested) = nested_classes(&class.members)
            .find(|nested| nested.name.as_ref().is_some_and(|n| n.as_str() == segment))
        else {
            return false;
        };
        class = nested;
    }
    nested_classes(&class.members).any(|nested| nested.name.as_ref() == Some(name))
}

/// Whether two members cannot both stand in a class (JLS 8.3, 8.4.2,
/// 8.8.2, 8.9.3). Method parameters first erase in their declaring scopes.
pub(super) fn clashes(
    file: &FileContext<'_>,
    scopes: &ClassScopes,
    a: &MemberItem,
    b: &MemberItem,
) -> bool {
    let same_params = |pa: (&[TypeParam], &[ParamItem]), pb: (&[TypeParam], &[ParamItem])| {
        pa.1.len() == pb.1.len()
            && pa.1.iter().zip(pb.1).all(|(x, y)| {
                let x = erasure(file, scopes, pa.0, &x.type_ref);
                let y = erasure(file, scopes, pb.0, &y.type_ref);
                x.is_some() && x == y
            })
    };
    match (a, b) {
        (MemberItem::Method(a), MemberItem::Method(b)) => {
            a.name == b.name
                && same_params((&a.type_params, &a.params), (&b.type_params, &b.params))
        }
        (MemberItem::Constructor(a), MemberItem::Constructor(b)) => {
            same_params((&a.type_params, &a.params), (&b.type_params, &b.params))
        }
        _ => field_name(a).is_some_and(|name| field_name(b) == Some(name)),
    }
}

fn field_name(member: &MemberItem) -> Option<&Name> {
    match member {
        MemberItem::Field(field) => Some(&field.name),
        MemberItem::EnumConstant(constant) => Some(&constant.name),
        _ => None,
    }
}

#[derive(PartialEq, Eq)]
enum Element {
    Primitive(PrimitiveType),
    Class(SmolStr),
}

fn erasure<'a>(
    file: &FileContext<'_>,
    scopes: &'a ClassScopes,
    method: &'a [TypeParam],
    mut ty: &'a TypeRef,
) -> Option<(usize, Element)> {
    let mut dims = 0;
    let mut scope = scopes.parameters.len();
    let mut in_method = true;
    let mut header = false;
    let mut bounds = method.len()
        + scopes
            .parameters
            .iter()
            .map(|params| params.len())
            .sum::<usize>();
    loop {
        match ty.unannotated() {
            TypeRef::Array { element, .. } => {
                dims += 1;
                ty = element;
            }
            TypeRef::Intersection(types) => ty = types.first()?,
            TypeRef::Primitive(primitive) => return Some((dims, Element::Primitive(*primitive))),
            TypeRef::Named {
                qualifier, name, ..
            } => {
                let head = qualifier.first().unwrap_or(name);
                let mut param = in_method
                    .then(|| method.iter().find(|param| param.name == *head))
                    .flatten()
                    .map(|p| (None, p));
                let mut canonical = None;
                if param.is_none() {
                    for depth in (1..=scope).rev() {
                        let parameters = &scopes.parameters[depth - 1];
                        if header && depth == scope {
                            // A class's bounds are written in its header,
                            // which contains its parameters but no members.
                            if let Some(p) = parameters.iter().find(|p| p.name == *head) {
                                param = Some((Some(depth), p));
                                break;
                            }
                            continue;
                        }
                        let declared = scopes.declared_id(file, depth, head);
                        if header && depth + 1 == scope {
                            // The innermost class surrounding a Java header
                            // supplies member classifiers before parameters.
                            canonical = declared
                                .map(|id| file.class_name(id))
                                .or_else(|| file.raw_nested_class(&scopes.path[..depth], head));
                            if canonical.is_some() {
                                break;
                            }
                        }
                        match file.raw_scope_head(&scopes.path[..depth], declared, parameters, head)
                        {
                            Some(JavaScopeHead::Class(class)) => {
                                canonical = Some(file.class_name(class));
                                break;
                            }
                            Some(JavaScopeHead::Parameter(index)) => {
                                param = Some((Some(depth), parameters.get(index)?));
                                break;
                            }
                            Some(JavaScopeHead::Ambiguous) => return None,
                            None => {}
                        }
                    }
                }
                if qualifier.is_empty()
                    && let Some((depth, param)) = param
                {
                    if let Some(depth) = depth {
                        scope = depth;
                        in_method = false;
                        header = true;
                    }
                    if let Some(bound) = param.bounds.first()
                        && bounds > 0
                    {
                        bounds -= 1;
                        ty = bound;
                        continue;
                    }
                    return Some((dims, Element::Class("java.lang.Object".into())));
                }
                // Follow a classifier head through the evolving tree, so the
                // simple and qualified names of a generated class agree.
                if canonical.is_none() && param.is_none() {
                    let simple = TypeRef::named([], head.clone());
                    canonical = file
                        .resolve_written_class(&[], &simple)
                        .or_else(|| file.qualify(&[head.as_str()]));
                }
                if let Some(mut canonical) = canonical {
                    if qualifier.is_empty() {
                        return Some((dims, Element::Class(canonical)));
                    }
                    let mut complete = true;
                    for segment in qualifier.iter().skip(1).chain([name]) {
                        if let Some(nested) = scopes.nested_path(file, &canonical, segment) {
                            canonical = nested;
                        } else {
                            let candidate = format!("{canonical}.{segment}");
                            let qualified = qualified_type(&candidate);
                            if let Some(nested) = file.resolve_written_class(&[], &qualified) {
                                canonical = nested;
                            } else {
                                complete = false;
                                break;
                            }
                        }
                    }
                    if complete {
                        return Some((dims, Element::Class(canonical)));
                    }
                }
                let enclosing = file.enclosing(&scopes.path[..scope - usize::from(header)]);
                let canonical = file
                    .resolve_written_class(&enclosing, ty)
                    .unwrap_or_else(|| {
                        let written: Vec<_> =
                            qualifier.iter().chain([name]).map(Name::as_str).collect();
                        file.qualify(&written)
                            .unwrap_or_else(|| format!("java.lang.{name}").into())
                    });
                return Some((dims, Element::Class(canonical)));
            }
            _ => return None,
        }
    }
}

fn qualified_type(path: &str) -> TypeRef {
    let (qualifier, name) = path.rsplit_once('.').unwrap_or(("", path));
    TypeRef::named(
        qualifier
            .split('.')
            .filter(|part| !part.is_empty())
            .map(Name::new)
            .collect::<Vec<_>>(),
        Name::new(name),
    )
}
