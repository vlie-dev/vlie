// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The Java nullability and mutability a Kotlin body is warned about.
//!
//! A type carries the enhancement an annotation in `warn` mode gives it, and
//! each rule is the one of kotlinc's checker of these warnings
//! (`FirExpressionJavaNullabilityWarningCheckers.kt`).

mod arguments;
mod builtin_operators;
mod extension_receivers;
mod gates;
mod lambda_values;
mod nullable_receivers;
mod read_only_receivers;
mod type_mismatch;

use vlie_hir_queries::{Expr, ExprId};
use vlie_inference_context::context::InferenceContext;
use vlie_inference_nullability_kotlin::{SelectedReceiverTarget, check_enhanced_dispatch_receiver};
use vlie_item_tree::{Item, Name};
use vlie_name_resolution::ResolvedName;
use vlie_salsa::{FileId, SourceFile};
use vlie_type_model::InferTy;

use crate::support::{Code, KOTLIN_LIBRARY, class, facade, reported, sources, ty};

/// The declaration an access selects.
#[derive(Copy, Clone)]
enum Target<'a> {
    /// The member of a class with a name and a number of parameters.
    Member(&'a str, &'a str, usize),
    /// The first top-level extension of a name, which a call finds by its
    /// file when it is a function, and by the class of its file otherwise.
    Extension(&'a str),
    /// The next one of that name.
    Overload(&'a str),
    /// The first one, found by the class of its file.
    OfFacade(&'a str),
    /// None: the access doesn't resolve.
    Nothing(&'a str),
}

impl<'a> Target<'a> {
    fn name(self) -> &'a str {
        match self {
            Self::Member(_, name, _)
            | Self::Extension(name)
            | Self::Overload(name)
            | Self::OfFacade(name)
            | Self::Nothing(name) => name,
        }
    }

    /// The declaration, with the number of its parameters.
    fn resolve<'db>(self, ctx: &InferenceContext<'db>) -> (ResolvedName<'db>, usize) {
        match self {
            Self::Member(owner, name, arity) => (member(ctx, owner, name, arity), arity),
            Self::Extension(name) => extensions(ctx, name).swap_remove(0).by_file(),
            Self::Overload(name) => extensions(ctx, name).swap_remove(1).by_file(),
            Self::OfFacade(name) => extensions(ctx, name).swap_remove(0).by_class(ctx),
            Self::Nothing(_) => (ResolvedName::Error, 0),
        }
    }
}

/// The member `name` of the class `owner` with `arity` parameters.
fn member<'db>(
    ctx: &InferenceContext<'db>,
    owner: &str,
    name: &str,
    arity: usize,
) -> ResolvedName<'db> {
    let owner = class(ctx, owner);
    let decl = ctx.type_decl(owner);
    let members = decl.members_named_in(ctx.db, ctx.file_import_map.language, &Name::new(name));
    let member_index = (members.iter().map(|member| member.member_index))
        .find(|&index| decl.member_param_count(ctx.db, index).unwrap_or_default() == arity)
        .unwrap_or_else(|| panic!("no member `{name}` of {arity} parameters"));
    ResolvedName::Member {
        owner,
        member_index,
    }
}

/// A top-level extension of the workspace.
struct Extension {
    file: SourceFile,
    index: u32,
    /// The parameters of a function, `None` for a property.
    arity: Option<usize>,
    file_id: FileId,
}

impl Extension {
    fn by_file<'db>(self) -> (ResolvedName<'db>, usize) {
        let name = ResolvedName::TopLevelFn {
            file: self.file_id,
            item_index: self.index,
        };
        (name, self.arity.expect("a function"))
    }

    fn by_class<'db>(self, ctx: &InferenceContext<'db>) -> (ResolvedName<'db>, usize) {
        let name = ResolvedName::Member {
            owner: facade(ctx, self.file),
            member_index: self.index,
        };
        (name, self.arity.unwrap_or_default())
    }
}

/// The top-level declarations `name`, in the order of the files.
fn extensions(ctx: &InferenceContext<'_>, name: &str) -> Vec<Extension> {
    (0..)
        .map_while(|raw| ctx.db.lookup_file(FileId::new(raw)))
        .flat_map(|file| {
            let items = &ctx.declarations(file).items;
            items.iter().enumerate().filter_map(move |(index, item)| {
                let arity = match item {
                    Item::Function(function) if function.name.as_str() == name => {
                        Some(function.params.len())
                    }
                    Item::Property(property) if property.name.as_str() == name => None,
                    _ => return None,
                };
                Some(Extension {
                    file,
                    index: u32::try_from(index).ok()?,
                    arity,
                    file_id: file.file_id(ctx.db),
                })
            })
        })
        .collect()
}

/// An access of the value `x` in a Kotlin function.
#[derive(Copy, Clone)]
struct Access<'a> {
    /// Declarations of the same file.
    declarations: &'a str,
    /// A file of the package `kotlin.collections`.
    library: &'a str,
    source: &'a str,
    /// The type of `x`.
    receiver: &'a str,
    target: Target<'a>,
}

impl<'a> Access<'a> {
    fn of(source: &'a str, receiver: &'a str, target: Target<'a>) -> Self {
        Self {
            declarations: "",
            library: "",
            source,
            receiver,
            target,
        }
    }

    fn with(self, declarations: &'a str) -> Self {
        Self {
            declarations,
            ..self
        }
    }

    fn with_library(self, library: &'a str) -> Self {
        Self { library, ..self }
    }

    /// What is reported of `x`.
    fn reports(self) -> Vec<String> {
        self.inspect_reports(reported)
    }

    fn inspect_reports<R>(self, read: impl FnOnce(&InferenceContext<'_>) -> R) -> R {
        let source = format!(
            "{}\nfun test(x: Any) {{ {} }}",
            self.declarations, self.source
        );
        let library = format!("package kotlin.collections\n{}", self.library);
        let code = Code::with_files(&[&KOTLIN_LIBRARY[..], &[&library]].concat(), &source);
        let mut ctx = code.context();
        let receiver = InferTy::Resolved(ty(&ctx, self.receiver));
        check(&mut ctx, &receiver, self.target);
        read(&ctx)
    }
}

/// Check the access of `x`, a value of the type `receiver`, that selects
/// `target`.
fn check<'db>(ctx: &mut InferenceContext<'db>, receiver: &InferTy<'db>, target: Target<'_>) {
    let (access, value) = access_of_x(ctx);
    let (resolved, arity) = target.resolve(ctx);
    let target = SelectedReceiverTarget {
        resolved: &resolved,
        member_name: target.name(),
        arity,
    };
    check_enhanced_dispatch_receiver(ctx, access, value, receiver, &target);
}

/// The access with the receiver `x`, and that receiver.
fn access_of_x<'db>(ctx: &InferenceContext<'db>) -> (ExprId<'db>, ExprId<'db>) {
    (ctx.bwsm.body.exprs.iter())
        .find_map(|(access, expr)| {
            let receiver = match expr {
                Expr::Call { receiver, .. } => (*receiver)?,
                Expr::FieldAccess { receiver, .. } => *receiver,
                _ => return None,
            };
            (sources(ctx, &[receiver]) == ["x"]).then_some((access, receiver))
        })
        .expect("an access of `x`")
}

/// Assert what is reported for each access.
fn assert_reports(rows: &[(Access<'_>, &[&str])]) {
    for (access, expected) in rows {
        assert_eq!(
            access.reports(),
            *expected,
            "`{}` on `{}` with `{}{}`",
            access.source,
            access.receiver,
            access.declarations,
            access.library
        );
    }
}
