// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use text_size::{TextRange, TextSize};
use vlie_core::FileId;
use vlie_hir_lower_java::{lower_function_body, lower_params};
use vlie_hir_model::lower::LoweringCtx;
use vlie_hir_model::{
    BodyWithSourceMap, Expr, ExprId, FunctionLoc, ItemLoc, JavaSites, Literal, LiteralKind, Stmt,
};
use vlie_parse_queries::{SyntaxNode, queries::full_cst};
use vlie_salsa::{SourceFile, TestDb};
use vlie_syntax_kind::SyntaxKind;

/// The CST is the input at the lowerer's boundary. No HIR query or downstream
/// analysis participates in the tests' decisions.
pub struct JavaCase {
    pub db: TestDb,
    pub file: SourceFile,
    pub id: FileId,
}

impl JavaCase {
    pub fn new(source: &str) -> Self {
        let mut db = TestDb::new();
        let (file, id) = db.add_java(source);
        db.seal_workspace();
        Self { db, file, id }
    }

    pub fn with_release(source: &str, release: u8) -> Self {
        let mut case = Self::new(source);
        let versions = vlie_salsa::LanguageVersions::new(
            case.db.db(),
            Default::default(),
            vlie_core::TargetVersions {
                java: vlie_core::JavaVersion(release),
                ..Default::default()
            },
        );
        case.db.db_mut().set_language_versions(versions);
        case
    }

    pub fn root(&self) -> SyntaxNode {
        full_cst(self.db.db(), self.file).cst()
    }

    pub fn ctx(&self) -> LoweringCtx<'_> {
        let db = self.db.db();
        LoweringCtx::new(
            db,
            FunctionLoc::of_member(db, self.id, ItemLoc::top_level(0), 0),
        )
    }

    pub fn method(&self, name: &str) -> SyntaxNode {
        self.root()
            .descendants()
            .find(|node| {
                node.kind() == SyntaxKind::METHOD_DECL
                    && vlie_hir_model::lower::util::node_ident_text(node).as_deref() == Some(name)
            })
            .expect("method CST")
    }

    pub fn lower_member(&self, node: &SyntaxNode) -> BodyWithSourceMap<'_> {
        let mut ctx = self.ctx();
        let params = lower_params(&mut ctx, node);
        let expr = lower_function_body(&mut ctx, node);
        ctx.finish(params, expr)
    }

    pub fn lower_method(&self, name: &str) -> BodyWithSourceMap<'_> {
        self.lower_member(&self.method(name))
    }

    pub fn sites<'db>(&self, body: &BodyWithSourceMap<'db>) -> JavaSites<'db> {
        // Direct lowering produces absolute source ranges, with base zero.
        vlie_hir_lower_java::lower_java::sites::record(
            &body.body,
            &body.source_map,
            &self.root(),
            TextSize::default(),
        )
    }
}

pub fn source_text(source: &str, range: TextRange) -> &str {
    &source[usize::from(range.start())..usize::from(range.end())]
}

pub fn return_expression<'db>(body: &BodyWithSourceMap<'db>) -> ExprId<'db> {
    let root = body.body.body_expr.expect("body expression");
    let Expr::Block { stmts, .. } = &body.body.exprs[root] else {
        panic!("expected a block");
    };
    let [stmt] = stmts.as_ref() else {
        panic!("expected one statement");
    };
    let Stmt::Expr(expr) = body.body.stmts[*stmt] else {
        panic!("expected expression statement");
    };
    let Expr::Return {
        value: Some(value), ..
    } = body.body.exprs[expr]
    else {
        panic!("expected a return value");
    };
    value
}

pub fn int_value<'db>(body: &BodyWithSourceMap<'db>, id: ExprId<'db>) -> i64 {
    let Expr::Literal(Literal {
        kind: LiteralKind::Int(value),
    }) = body.body.exprs[id]
    else {
        panic!("expected integer literal");
    };
    value
}
