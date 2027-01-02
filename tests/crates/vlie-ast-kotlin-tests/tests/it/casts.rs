// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Typed casts accept exactly their concrete node kinds.

use vlie_ast_kotlin::*;
use vlie_syntax::parser::{AstNode, SyntaxNode, VlieLang};
use vlie_syntax_kind::SyntaxKind::{self, *};

fn assert_cast<N: AstNode>(nodes: &[SyntaxNode], expected: &[SyntaxKind]) {
    for node in nodes {
        let kind = node.kind();
        let allowed = expected.contains(&kind);
        assert_eq!(
            N::can_cast(kind),
            allowed,
            "{}: {kind:?}",
            std::any::type_name::<N>()
        );
        let typed = N::cast(node.clone());
        assert_eq!(
            typed.as_ref().map(AstNode::syntax),
            allowed.then_some(node),
            "{}: {kind:?}",
            std::any::type_name::<N>()
        );
    }
}

#[test]
fn casts_accept_exactly_their_declared_kinds() {
    let nodes: Vec<_> = (0..=u16::MAX)
        .filter_map(SyntaxKind::from_raw)
        .map(|kind| {
            let mut builder = rowan::GreenNodeBuilder::new();
            builder.start_node(VlieLang::kind_to_raw(kind));
            builder.finish_node();
            SyntaxNode::new_root(builder.finish())
        })
        .collect();
    assert_cast::<KtSourceFile>(&nodes, &[KT_SOURCE_FILE]);
    assert_cast::<KtAnnotation>(&nodes, &[KT_ANNOTATION]);
    assert_cast::<KtPackageDirective>(&nodes, &[KT_PACKAGE_DIRECTIVE]);
    assert_cast::<KtImportDirective>(&nodes, &[KT_IMPORT_DIRECTIVE]);
    assert_cast::<KtForStmt>(&nodes, &[KT_FOR_STMT]);
    assert_cast::<KtWhileStmt>(&nodes, &[KT_WHILE_STMT]);
    assert_cast::<KtDoWhileStmt>(&nodes, &[KT_DO_WHILE_STMT]);
    assert_cast::<KtAssignmentStmt>(&nodes, &[KT_ASSIGNMENT_STMT]);
    assert_cast::<KtNameRef>(&nodes, &[KT_NAME_REF]);
    assert_cast::<KtName>(&nodes, &[KT_NAME]);
    assert_cast::<KtClassDecl>(&nodes, &[KT_CLASS_DECL]);
    assert_cast::<KtObjectDecl>(&nodes, &[KT_OBJECT_DECL]);
    assert_cast::<KtFunDecl>(&nodes, &[KT_FUN_DECL]);
    assert_cast::<KtPropertyDecl>(&nodes, &[KT_PROPERTY_DECL]);
    assert_cast::<KtTypealiasDecl>(&nodes, &[KT_TYPEALIAS_DECL]);
    assert_cast::<KtSecondaryConstructor>(&nodes, &[KT_SECONDARY_CONSTRUCTOR]);
    assert_cast::<KtInitBlock>(&nodes, &[KT_INIT_BLOCK]);
    assert_cast::<KtEnumEntry>(&nodes, &[KT_ENUM_ENTRY]);
    assert_cast::<KtModifierList>(&nodes, &[KT_MODIFIER_LIST]);
    assert_cast::<KtContextReceiverList>(&nodes, &[KT_CONTEXT_RECEIVER_LIST]);
    assert_cast::<KtTypeParamList>(&nodes, &[KT_TYPE_PARAM_LIST]);
    assert_cast::<KtPrimaryConstructor>(&nodes, &[KT_PRIMARY_CONSTRUCTOR]);
    assert_cast::<KtSuperTypeList>(&nodes, &[KT_SUPER_TYPE_LIST]);
    assert_cast::<KtTypeConstraintList>(&nodes, &[KT_TYPE_CONSTRAINT_LIST]);
    assert_cast::<KtClassBody>(&nodes, &[KT_CLASS_BODY]);
    assert_cast::<KtReceiverType>(&nodes, &[KT_RECEIVER_TYPE]);
    assert_cast::<KtParamList>(&nodes, &[KT_PARAM_LIST]);
    assert_cast::<KtBlock>(&nodes, &[KT_BLOCK]);
    assert_cast::<KtDestructuringDecl>(&nodes, &[KT_DESTRUCTURING_DECL]);
    assert_cast::<KtPropertyDelegate>(&nodes, &[KT_PROPERTY_DELEGATE]);
    assert_cast::<KtGetter>(&nodes, &[KT_GETTER]);
    assert_cast::<KtSetter>(&nodes, &[KT_SETTER]);
    assert_cast::<KtBackingField>(&nodes, &[KT_BACKING_FIELD]);
    assert_cast::<KtConstructorDelegationCall>(&nodes, &[KT_CONSTRUCTOR_DELEGATION_CALL]);
    assert_cast::<KtValueArgList>(&nodes, &[KT_VALUE_ARG_LIST]);
    assert_cast::<KtClassParamList>(&nodes, &[KT_CLASS_PARAM_LIST]);
    assert_cast::<KtClassParam>(&nodes, &[KT_CLASS_PARAM]);
    assert_cast::<KtParam>(&nodes, &[KT_PARAM]);
    assert_cast::<KtBinaryExpr>(&nodes, &[KT_BINARY_EXPR]);
    assert_cast::<KtUnaryExpr>(&nodes, &[KT_UNARY_EXPR]);
    assert_cast::<KtPostfixExpr>(&nodes, &[KT_POSTFIX_EXPR]);
    assert_cast::<KtAsExpr>(&nodes, &[KT_AS_EXPR]);
    assert_cast::<KtIsExpr>(&nodes, &[KT_IS_EXPR]);
    assert_cast::<KtInExpr>(&nodes, &[KT_IN_EXPR]);
    assert_cast::<KtElvisExpr>(&nodes, &[KT_ELVIS_EXPR]);
    assert_cast::<KtInfixExpr>(&nodes, &[KT_INFIX_EXPR]);
    assert_cast::<KtCallExpr>(&nodes, &[KT_CALL_EXPR]);
    assert_cast::<KtDotExpr>(&nodes, &[KT_DOT_EXPR]);
    assert_cast::<KtSafeAccessExpr>(&nodes, &[KT_SAFE_ACCESS_EXPR]);
    assert_cast::<KtIndexExpr>(&nodes, &[KT_INDEX_EXPR]);
    assert_cast::<KtLambdaExpr>(&nodes, &[KT_LAMBDA_EXPR]);
    assert_cast::<KtIfExpr>(&nodes, &[KT_IF_EXPR]);
    assert_cast::<KtWhenExpr>(&nodes, &[KT_WHEN_EXPR]);
    assert_cast::<KtTryExpr>(&nodes, &[KT_TRY_EXPR]);
    assert_cast::<KtJumpExpr>(&nodes, &[KT_JUMP_EXPR]);
    assert_cast::<KtObjectLiteral>(&nodes, &[KT_OBJECT_LITERAL]);
    assert_cast::<KtCallableRef>(&nodes, &[KT_CALLABLE_REF]);
    assert_cast::<KtParenExpr>(&nodes, &[KT_PAREN_EXPR]);
    assert_cast::<KtLiteralExpr>(&nodes, &[KT_LITERAL_EXPR]);
    assert_cast::<KtNameExpr>(&nodes, &[KT_NAME_EXPR]);
    assert_cast::<KtThisExpr>(&nodes, &[KT_THIS_EXPR]);
    assert_cast::<KtSuperExpr>(&nodes, &[KT_SUPER_EXPR]);
    assert_cast::<KtStringTemplateExpr>(&nodes, &[KT_STRING_TEMPLATE_EXPR]);
    assert_cast::<KtLabeledExpr>(&nodes, &[KT_LABELED_EXPR]);
    assert_cast::<KtAnnotatedExpr>(&nodes, &[KT_ANNOTATED_EXPR]);
    assert_cast::<KtSpreadExpr>(&nodes, &[KT_SPREAD_EXPR]);
    assert_cast::<KtRangeExpr>(&nodes, &[KT_RANGE_EXPR]);
    assert_cast::<KtCollectionLiteralExpr>(&nodes, &[KT_COLLECTION_LITERAL_EXPR]);
    assert_cast::<KtAnonymousFunExpr>(&nodes, &[KT_ANONYMOUS_FUN_EXPR]);
    assert_cast::<KtTypeArgList>(&nodes, &[KT_TYPE_ARG_LIST]);
    assert_cast::<KtLambdaParamList>(&nodes, &[KT_LAMBDA_PARAM_LIST]);
    assert_cast::<KtWhenSubject>(&nodes, &[KT_WHEN_SUBJECT]);
    assert_cast::<KtWhenEntry>(&nodes, &[KT_WHEN_ENTRY]);
    assert_cast::<KtCatchClause>(&nodes, &[KT_CATCH_CLAUSE]);
    assert_cast::<KtFinallyClause>(&nodes, &[KT_FINALLY_CLAUSE]);
    assert_cast::<KtLabel>(&nodes, &[KT_LABEL]);
    assert_cast::<KtNullableType>(&nodes, &[KT_NULLABLE_TYPE]);
    assert_cast::<KtFunctionType>(&nodes, &[KT_FUNCTION_TYPE]);
    assert_cast::<KtUserType>(&nodes, &[KT_USER_TYPE]);
    assert_cast::<KtParenType>(&nodes, &[KT_PAREN_TYPE]);
    assert_cast::<KtDefinitelyNonNullType>(&nodes, &[KT_DEFINITELY_NON_NULL_TYPE]);
    assert_cast::<KtTypeProjection>(&nodes, &[KT_TYPE_PROJECTION]);
    assert_cast::<KtTypeParam>(&nodes, &[KT_TYPE_PARAM]);
    assert_cast::<KtTypeConstraint>(&nodes, &[KT_TYPE_CONSTRAINT]);
    assert_cast::<KtWhenCondition>(&nodes, &[KT_WHEN_CONDITION]);
    assert_cast::<KtWhenGuard>(&nodes, &[KT_WHEN_GUARD]);
    assert_cast::<KtAnnotationEntry>(&nodes, &[KT_ANNOTATION_ENTRY]);
    assert_cast::<KtValueArg>(&nodes, &[KT_VALUE_ARG]);
    assert_cast::<KtDelegationSpecifier>(&nodes, &[KT_DELEGATION_SPECIFIER]);
    assert_cast::<KtLambdaParam>(&nodes, &[KT_LAMBDA_PARAM]);
    assert_cast::<KtDestructuringComponent>(&nodes, &[KT_DESTRUCTURING_COMPONENT]);
    assert_cast::<KtDeclaration>(
        &nodes,
        &[
            KT_CLASS_DECL,
            KT_ENUM_ENTRY,
            KT_FUN_DECL,
            KT_INIT_BLOCK,
            KT_OBJECT_DECL,
            KT_PROPERTY_DECL,
            KT_SECONDARY_CONSTRUCTOR,
            KT_TYPEALIAS_DECL,
        ],
    );
    assert_cast::<KtExpr>(
        &nodes,
        &[
            KT_ANNOTATED_EXPR,
            KT_ANONYMOUS_FUN_EXPR,
            KT_AS_EXPR,
            KT_BINARY_EXPR,
            KT_CALLABLE_REF,
            KT_CALL_EXPR,
            KT_COLLECTION_LITERAL_EXPR,
            KT_DOT_EXPR,
            KT_ELVIS_EXPR,
            KT_IF_EXPR,
            KT_INDEX_EXPR,
            KT_INFIX_EXPR,
            KT_IN_EXPR,
            KT_IS_EXPR,
            KT_JUMP_EXPR,
            KT_LABELED_EXPR,
            KT_LAMBDA_EXPR,
            KT_LITERAL_EXPR,
            KT_NAME_EXPR,
            KT_OBJECT_LITERAL,
            KT_PAREN_EXPR,
            KT_POSTFIX_EXPR,
            KT_RANGE_EXPR,
            KT_SAFE_ACCESS_EXPR,
            KT_SPREAD_EXPR,
            KT_STRING_TEMPLATE_EXPR,
            KT_SUPER_EXPR,
            KT_THIS_EXPR,
            KT_TRY_EXPR,
            KT_UNARY_EXPR,
            KT_WHEN_EXPR,
        ],
    );
    assert_cast::<KtType>(
        &nodes,
        &[
            KT_DEFINITELY_NON_NULL_TYPE,
            KT_FUNCTION_TYPE,
            KT_NULLABLE_TYPE,
            KT_PAREN_TYPE,
            KT_USER_TYPE,
        ],
    );
    assert_cast::<KtStatement>(
        &nodes,
        &[
            KT_ANNOTATED_EXPR,
            KT_ANONYMOUS_FUN_EXPR,
            KT_ASSIGNMENT_STMT,
            KT_AS_EXPR,
            KT_BINARY_EXPR,
            KT_CALLABLE_REF,
            KT_CALL_EXPR,
            KT_CLASS_DECL,
            KT_COLLECTION_LITERAL_EXPR,
            KT_DOT_EXPR,
            KT_DO_WHILE_STMT,
            KT_ELVIS_EXPR,
            KT_ENUM_ENTRY,
            KT_FOR_STMT,
            KT_FUN_DECL,
            KT_IF_EXPR,
            KT_INDEX_EXPR,
            KT_INFIX_EXPR,
            KT_INIT_BLOCK,
            KT_IN_EXPR,
            KT_IS_EXPR,
            KT_JUMP_EXPR,
            KT_LABELED_EXPR,
            KT_LAMBDA_EXPR,
            KT_LITERAL_EXPR,
            KT_NAME_EXPR,
            KT_OBJECT_DECL,
            KT_OBJECT_LITERAL,
            KT_PAREN_EXPR,
            KT_POSTFIX_EXPR,
            KT_PROPERTY_DECL,
            KT_RANGE_EXPR,
            KT_SAFE_ACCESS_EXPR,
            KT_SECONDARY_CONSTRUCTOR,
            KT_SPREAD_EXPR,
            KT_STRING_TEMPLATE_EXPR,
            KT_SUPER_EXPR,
            KT_THIS_EXPR,
            KT_TRY_EXPR,
            KT_TYPEALIAS_DECL,
            KT_UNARY_EXPR,
            KT_WHEN_EXPR,
            KT_WHILE_STMT,
        ],
    );
    assert_cast::<KtBody>(
        &nodes,
        &[
            KT_ANNOTATED_EXPR,
            KT_ANONYMOUS_FUN_EXPR,
            KT_ASSIGNMENT_STMT,
            KT_AS_EXPR,
            KT_BINARY_EXPR,
            KT_BLOCK,
            KT_CALLABLE_REF,
            KT_CALL_EXPR,
            KT_CLASS_DECL,
            KT_COLLECTION_LITERAL_EXPR,
            KT_DOT_EXPR,
            KT_DO_WHILE_STMT,
            KT_ELVIS_EXPR,
            KT_ENUM_ENTRY,
            KT_FOR_STMT,
            KT_FUN_DECL,
            KT_IF_EXPR,
            KT_INDEX_EXPR,
            KT_INFIX_EXPR,
            KT_INIT_BLOCK,
            KT_IN_EXPR,
            KT_IS_EXPR,
            KT_JUMP_EXPR,
            KT_LABELED_EXPR,
            KT_LAMBDA_EXPR,
            KT_LITERAL_EXPR,
            KT_NAME_EXPR,
            KT_OBJECT_DECL,
            KT_OBJECT_LITERAL,
            KT_PAREN_EXPR,
            KT_POSTFIX_EXPR,
            KT_PROPERTY_DECL,
            KT_RANGE_EXPR,
            KT_SAFE_ACCESS_EXPR,
            KT_SECONDARY_CONSTRUCTOR,
            KT_SPREAD_EXPR,
            KT_STRING_TEMPLATE_EXPR,
            KT_SUPER_EXPR,
            KT_THIS_EXPR,
            KT_TRY_EXPR,
            KT_TYPEALIAS_DECL,
            KT_UNARY_EXPR,
            KT_WHEN_EXPR,
            KT_WHILE_STMT,
        ],
    );
    assert_cast::<KtTrailingLambda>(
        &nodes,
        &[KT_ANNOTATED_EXPR, KT_LABELED_EXPR, KT_LAMBDA_EXPR],
    );
}
