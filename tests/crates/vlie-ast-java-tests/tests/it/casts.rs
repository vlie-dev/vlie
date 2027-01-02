// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Typed casts accept exactly their concrete node kinds.

use vlie_ast_java::*;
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
    assert_cast::<SourceFile>(&nodes, &[SOURCE_FILE]);
    assert_cast::<ModifierList>(&nodes, &[MODIFIER_LIST]);
    assert_cast::<PackageDecl>(&nodes, &[PACKAGE_DECL]);
    assert_cast::<ImportDecl>(&nodes, &[IMPORT_DECL]);
    assert_cast::<ImportModuleDecl>(&nodes, &[IMPORT_MODULE_DECL]);
    assert_cast::<NameRef>(&nodes, &[NAME_REF]);
    assert_cast::<ClassDecl>(&nodes, &[CLASS_DECL]);
    assert_cast::<InterfaceDecl>(&nodes, &[INTERFACE_DECL]);
    assert_cast::<EnumDecl>(&nodes, &[ENUM_DECL]);
    assert_cast::<RecordDecl>(&nodes, &[RECORD_DECL]);
    assert_cast::<AnnotationDecl>(&nodes, &[ANNOTATION_DECL]);
    assert_cast::<ModuleDecl>(&nodes, &[MODULE_DECL]);
    assert_cast::<Name>(&nodes, &[NAME]);
    assert_cast::<TypeParamList>(&nodes, &[TYPE_PARAM_LIST]);
    assert_cast::<SuperClass>(&nodes, &[SUPER_CLASS]);
    assert_cast::<ImplementsList>(&nodes, &[IMPLEMENTS_LIST]);
    assert_cast::<PermitsList>(&nodes, &[PERMITS_LIST]);
    assert_cast::<ClassBody>(&nodes, &[CLASS_BODY]);
    assert_cast::<ExtendsList>(&nodes, &[EXTENDS_LIST]);
    assert_cast::<EnumBody>(&nodes, &[ENUM_BODY]);
    assert_cast::<ParamList>(&nodes, &[PARAM_LIST]);
    assert_cast::<MethodDecl>(&nodes, &[METHOD_DECL]);
    assert_cast::<Dimensions>(&nodes, &[DIMENSIONS]);
    assert_cast::<ThrowsList>(&nodes, &[THROWS_LIST]);
    assert_cast::<Block>(&nodes, &[BLOCK]);
    assert_cast::<FieldDecl>(&nodes, &[FIELD_DECL]);
    assert_cast::<Declarator>(&nodes, &[DECLARATOR]);
    assert_cast::<ConstructorDecl>(&nodes, &[CONSTRUCTOR_DECL]);
    assert_cast::<EnumConstant>(&nodes, &[ENUM_CONSTANT]);
    assert_cast::<ArgList>(&nodes, &[ARG_LIST]);
    assert_cast::<RecordComponent>(&nodes, &[RECORD_COMPONENT]);
    assert_cast::<Annotation>(&nodes, &[ANNOTATION]);
    assert_cast::<InitializerBlock>(&nodes, &[INITIALIZER_BLOCK]);
    assert_cast::<LocalVarDecl>(&nodes, &[LOCAL_VAR_DECL]);
    assert_cast::<IfStmt>(&nodes, &[IF_STMT]);
    assert_cast::<ForStmt>(&nodes, &[FOR_STMT]);
    assert_cast::<ForEachStmt>(&nodes, &[FOR_EACH_STMT]);
    assert_cast::<WhileStmt>(&nodes, &[WHILE_STMT]);
    assert_cast::<DoWhileStmt>(&nodes, &[DO_WHILE_STMT]);
    assert_cast::<SwitchStmt>(&nodes, &[SWITCH_STMT]);
    assert_cast::<ReturnStmt>(&nodes, &[RETURN_STMT]);
    assert_cast::<ThrowStmt>(&nodes, &[THROW_STMT]);
    assert_cast::<TryStmt>(&nodes, &[TRY_STMT]);
    assert_cast::<BreakStmt>(&nodes, &[BREAK_STMT]);
    assert_cast::<ContinueStmt>(&nodes, &[CONTINUE_STMT]);
    assert_cast::<AssertStmt>(&nodes, &[ASSERT_STMT]);
    assert_cast::<SynchronizedStmt>(&nodes, &[SYNCHRONIZED_STMT]);
    assert_cast::<LabeledStmt>(&nodes, &[LABELED_STMT]);
    assert_cast::<ExprStmt>(&nodes, &[EXPR_STMT]);
    assert_cast::<EmptyStmt>(&nodes, &[EMPTY_STMT]);
    assert_cast::<YieldStmt>(&nodes, &[YIELD_STMT]);
    assert_cast::<SwitchBody>(&nodes, &[SWITCH_BODY]);
    assert_cast::<ResourceList>(&nodes, &[RESOURCE_LIST]);
    assert_cast::<CatchClause>(&nodes, &[CATCH_CLAUSE]);
    assert_cast::<FinallyClause>(&nodes, &[FINALLY_CLAUSE]);
    assert_cast::<BinaryExpr>(&nodes, &[BINARY_EXPR]);
    assert_cast::<UnaryExpr>(&nodes, &[UNARY_EXPR]);
    assert_cast::<PostfixExpr>(&nodes, &[POSTFIX_EXPR]);
    assert_cast::<CastExpr>(&nodes, &[CAST_EXPR]);
    assert_cast::<TernaryExpr>(&nodes, &[TERNARY_EXPR]);
    assert_cast::<AssignExpr>(&nodes, &[ASSIGN_EXPR]);
    assert_cast::<CallExpr>(&nodes, &[CALL_EXPR]);
    assert_cast::<FieldAccessExpr>(&nodes, &[FIELD_ACCESS_EXPR]);
    assert_cast::<ArrayAccessExpr>(&nodes, &[ARRAY_ACCESS_EXPR]);
    assert_cast::<NewExpr>(&nodes, &[NEW_EXPR]);
    assert_cast::<NewArrayExpr>(&nodes, &[NEW_ARRAY_EXPR]);
    assert_cast::<LambdaExpr>(&nodes, &[LAMBDA_EXPR]);
    assert_cast::<MethodRefExpr>(&nodes, &[METHOD_REF_EXPR]);
    assert_cast::<InstanceofExpr>(&nodes, &[INSTANCEOF_EXPR]);
    assert_cast::<SwitchExpr>(&nodes, &[SWITCH_EXPR]);
    assert_cast::<LiteralExpr>(&nodes, &[LITERAL_EXPR]);
    assert_cast::<NameExpr>(&nodes, &[NAME_EXPR]);
    assert_cast::<ParenExpr>(&nodes, &[PAREN_EXPR]);
    assert_cast::<ThisExpr>(&nodes, &[THIS_EXPR]);
    assert_cast::<SuperExpr>(&nodes, &[SUPER_EXPR]);
    assert_cast::<ClassLiteralExpr>(&nodes, &[CLASS_LITERAL_EXPR]);
    assert_cast::<TypeArgList>(&nodes, &[TYPE_ARG_LIST]);
    assert_cast::<ArrayInitExpr>(&nodes, &[ARRAY_INIT_EXPR]);
    assert_cast::<TypePattern>(&nodes, &[TYPE_PATTERN]);
    assert_cast::<RecordPattern>(&nodes, &[RECORD_PATTERN]);
    assert_cast::<UnnamedPattern>(&nodes, &[UNNAMED_PATTERN]);
    assert_cast::<PrimitiveType>(&nodes, &[PRIMITIVE_TYPE]);
    assert_cast::<ClassType>(&nodes, &[CLASS_TYPE]);
    assert_cast::<ArrayType>(&nodes, &[ARRAY_TYPE]);
    assert_cast::<WildcardType>(&nodes, &[WILDCARD_TYPE]);
    assert_cast::<VarType>(&nodes, &[VAR_TYPE]);
    assert_cast::<TypeArg>(&nodes, &[TYPE_ARG]);
    assert_cast::<TypeParam>(&nodes, &[TYPE_PARAM]);
    assert_cast::<TypeBound>(&nodes, &[TYPE_BOUND]);
    assert_cast::<AnnotationElem>(&nodes, &[ANNOTATION_ELEM]);
    assert_cast::<Param>(&nodes, &[PARAM]);
    assert_cast::<SwitchCase>(&nodes, &[SWITCH_CASE]);
    assert_cast::<SwitchRule>(&nodes, &[SWITCH_RULE]);
    assert_cast::<ModuleBody>(&nodes, &[MODULE_BODY]);
    assert_cast::<ModuleDirective>(&nodes, &[MODULE_DIRECTIVE]);
    assert_cast::<Item>(
        &nodes,
        &[
            ANNOTATION_DECL,
            CLASS_DECL,
            ENUM_DECL,
            INTERFACE_DECL,
            MODULE_DECL,
            RECORD_DECL,
        ],
    );
    assert_cast::<Type>(
        &nodes,
        &[
            ARRAY_TYPE,
            CLASS_TYPE,
            PRIMITIVE_TYPE,
            VAR_TYPE,
            WILDCARD_TYPE,
        ],
    );
    assert_cast::<ElementValue>(
        &nodes,
        &[
            ANNOTATION,
            ARRAY_ACCESS_EXPR,
            ASSIGN_EXPR,
            BINARY_EXPR,
            CALL_EXPR,
            CAST_EXPR,
            CLASS_LITERAL_EXPR,
            FIELD_ACCESS_EXPR,
            INSTANCEOF_EXPR,
            LAMBDA_EXPR,
            LITERAL_EXPR,
            METHOD_REF_EXPR,
            NAME_EXPR,
            NEW_ARRAY_EXPR,
            NEW_EXPR,
            PAREN_EXPR,
            POSTFIX_EXPR,
            SUPER_EXPR,
            SWITCH_EXPR,
            TERNARY_EXPR,
            THIS_EXPR,
            UNARY_EXPR,
        ],
    );
    assert_cast::<Stmt>(
        &nodes,
        &[
            ANNOTATION_DECL,
            ASSERT_STMT,
            BLOCK,
            BREAK_STMT,
            CLASS_DECL,
            CONTINUE_STMT,
            DO_WHILE_STMT,
            EMPTY_STMT,
            ENUM_DECL,
            EXPR_STMT,
            FOR_EACH_STMT,
            FOR_STMT,
            IF_STMT,
            INTERFACE_DECL,
            LABELED_STMT,
            LOCAL_VAR_DECL,
            RECORD_DECL,
            RETURN_STMT,
            SWITCH_STMT,
            SYNCHRONIZED_STMT,
            THROW_STMT,
            TRY_STMT,
            WHILE_STMT,
            YIELD_STMT,
        ],
    );
    assert_cast::<Expr>(
        &nodes,
        &[
            ARRAY_ACCESS_EXPR,
            ASSIGN_EXPR,
            BINARY_EXPR,
            CALL_EXPR,
            CAST_EXPR,
            CLASS_LITERAL_EXPR,
            FIELD_ACCESS_EXPR,
            INSTANCEOF_EXPR,
            LAMBDA_EXPR,
            LITERAL_EXPR,
            METHOD_REF_EXPR,
            NAME_EXPR,
            NEW_ARRAY_EXPR,
            NEW_EXPR,
            PAREN_EXPR,
            POSTFIX_EXPR,
            SUPER_EXPR,
            SWITCH_EXPR,
            TERNARY_EXPR,
            THIS_EXPR,
            UNARY_EXPR,
        ],
    );
    assert_cast::<VarInit>(
        &nodes,
        &[
            ARRAY_ACCESS_EXPR,
            ARRAY_INIT_EXPR,
            ASSIGN_EXPR,
            BINARY_EXPR,
            CALL_EXPR,
            CAST_EXPR,
            CLASS_LITERAL_EXPR,
            FIELD_ACCESS_EXPR,
            INSTANCEOF_EXPR,
            LAMBDA_EXPR,
            LITERAL_EXPR,
            METHOD_REF_EXPR,
            NAME_EXPR,
            NEW_ARRAY_EXPR,
            NEW_EXPR,
            PAREN_EXPR,
            POSTFIX_EXPR,
            SUPER_EXPR,
            SWITCH_EXPR,
            TERNARY_EXPR,
            THIS_EXPR,
            UNARY_EXPR,
        ],
    );
    assert_cast::<Pattern>(&nodes, &[RECORD_PATTERN, TYPE_PATTERN, UNNAMED_PATTERN]);
}
