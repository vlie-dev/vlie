// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Focused unit tests for inference type attribution.

#[cfg(test)]
use vlie_test_support as _;

#[cfg(test)]
mod tests {
    mod class_record_branches;
    mod compilation_branches;
    mod functional_branches;
    mod functional_contracts;
    mod invocation_branches;
    mod invocation_contracts;
    mod member_branches;
    mod operand_branches;
    mod operand_contracts;
    mod operator_and_target_branches;
    mod projection_contracts;
    mod signature_branches;
    mod signature_contracts;

    inventory::submit! { vlie_test_mocks::body_inference::PROVIDER }

    inventory::submit! { vlie_test_mocks::body_inference::SAM_PROVIDER }

    use vlie_declaration_types::ItemLoc;
    use vlie_hir_queries::{Expr, ExprId, FunctionLoc};
    use vlie_inference_context::context::{Expected, InferenceContext};
    use vlie_inference_type_attribution as attribution;
    use vlie_item_tree::{Item, Name, TypeRef, Variance, Visibility};
    use vlie_salsa::{Db, SourceFile, TypeId};
    use vlie_test_mocks::TestDb;
    use vlie_type_model::{InferTy, Nullability, PrimitiveType as P, Type, TypeArg, TypeKind};

    fn context<'db>(fixture: &'db TestDb, file: SourceFile, item: u32) -> InferenceContext<'db> {
        let db = fixture.db();
        let func = FunctionLoc::of_member(db, file.file_id(db), ItemLoc::top_level(item), 0);
        InferenceContext::new(
            db,
            func,
            vlie_hir_queries::function_body(db, func),
            vlie_name_resolution::file_import_map(db, file),
        )
    }

    fn applied<'db>(db: &'db dyn Db, base: TypeId<'db>, args: Vec<TypeArg<'db>>) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Applied {
                base,
                args: args.into(),
                outer: None,
            },
            Nullability::NotNull,
        )
    }

    fn function<'db>(
        db: &'db dyn Db,
        receiver: Option<Type<'db>>,
        params: &[Type<'db>],
        ret: Type<'db>,
    ) -> Type<'db> {
        Type::new(
            db,
            TypeKind::Function {
                receiver,
                params: params.into(),
                ret,
                suspend: false,
            },
            Nullability::NotNull,
        )
    }

    fn expression<'db>(
        ctx: &InferenceContext<'db>,
        pred: impl Fn(&Expr<'db>) -> bool,
    ) -> ExprId<'db> {
        ctx.bwsm
            .body
            .exprs
            .iter()
            .find_map(|(id, expr)| pred(expr).then_some(id))
            .expect("modeled expression")
    }

    fn int<'db>(db: &'db dyn Db) -> Type<'db> {
        Type::new_primitive(db, P::Int)
    }
}
