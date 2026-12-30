// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type and type-argument parsing steps for [`JavaDriver`].
//!
//! Runs on the same heap-backed task stack as expressions, statements,
//! annotations, patterns, and declarations so alternating type/annotation/expr
//! nesting uses O(1) native stack (`REQ-9889`).

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::annotation::AnnTask;
use super::{JavaDriver, JavaTask};
use crate::parser::java::declarations;
use crate::parser::java::lookahead;
use crate::parser::java::types::{
    expect_closing_angle, is_array_annotation_prefix, is_primitive_type, parse_primitive_type,
};
use crate::parser::marker::Marker;
use vlie_common::DiagnosticKind;

pub(super) enum JavaTypeTask {
    /// Parse a Java type (with or without trailing array dimensions).
    ParseType { with_dims: bool },
    /// Consume leading `@Ann`s before a type, then dispatch primitive or class type.
    ParseTypeAnnsLoop { m: Marker, with_dims: bool },
    /// Parse a `CLASS_TYPE` starting at its first identifier.
    ClassType { m: Marker, allows_diamond: bool },
    /// Continue qualified `. [@Ann]* Ident [<...>]` segments on `CLASS_TYPE`.
    ClassTypeNext {
        m: Marker,
        allows_diamond: bool,
        after_diamond: bool,
    },
    /// Consume `@Ann`s after `.` in a qualified `CLASS_TYPE`.
    ClassTypeDotAnns { m: Marker, allows_diamond: bool },
    /// Complete a `VAR_TYPE` after its optional `<...>`.
    VarTypeFinish { m: Marker },
    /// Optionally wrap `self.last_type` in `ARRAY_TYPE` dimensions.
    FinishDims { with_dims: bool },
    /// Loop over `[@Ann]* []` array dimension pairs.
    ArrayDimsLoop { arr_m: Marker, dims_m: Marker },
    /// Consume `@Ann`s before a single `[]` array dimension.
    ArrayDimAnns { arr_m: Marker, dims_m: Marker },
    /// Parse a `< TypeArg (, TypeArg)* >` list (acquires `DepthGuard`).
    TypeArgList { allows_diamond: bool },
    /// Continue `, TypeArg` loop inside `TYPE_ARG_LIST`.
    TypeArgLoop {
        m: Marker,
        start: usize,
        _depth: DepthGuard,
        first: bool,
    },
    /// Parse one `TYPE_ARG`.
    TypeArg,
    /// Consume leading `@Ann`s before `?` in an annotated wildcard `TYPE_ARG`.
    TypeArgWildcardAnns { m: Marker },
    /// Finish a `TYPE_ARG` node.
    TypeArgFinish { m: Marker },
    /// Finish a `WILDCARD_TYPE` node.
    WildcardFinish { m: Marker },
    /// Parse a comma-separated type list (`extends`, `implements`, `permits`, `throws`).
    TypeList {
        kind: SyntaxKind,
        diag: DiagnosticKind,
    },
    /// Continue comma-separated type list after one type.
    TypeListLoop {
        m: Marker,
        kind: SyntaxKind,
        diag: DiagnosticKind,
    },
}

impl JavaDriver<'_, '_> {
    pub(super) fn push_type(&mut self, task: JavaTypeTask) {
        self.tasks.push(JavaTask::Type(Box::new(task)));
    }

    pub(super) fn step_type(&mut self, task: JavaTypeTask) {
        match task {
            JavaTypeTask::ParseType { with_dims } => self.step_parse_type(with_dims),
            JavaTypeTask::ParseTypeAnnsLoop { m, with_dims } => {
                self.step_parse_type_anns_loop(m, with_dims);
            }
            JavaTypeTask::ClassType { m, allows_diamond } => {
                self.step_class_type(m, allows_diamond);
            }
            JavaTypeTask::ClassTypeNext {
                m,
                allows_diamond,
                after_diamond,
            } => self.step_class_type_next(m, allows_diamond, after_diamond),
            JavaTypeTask::ClassTypeDotAnns { m, allows_diamond } => {
                self.step_class_type_dot_anns(m, allows_diamond);
            }
            JavaTypeTask::VarTypeFinish { m } => {
                self.last_type = Some(m.complete(self.p, SyntaxKind::VAR_TYPE));
            }
            JavaTypeTask::FinishDims { with_dims } => {
                if with_dims {
                    self.start_dims_after_last_type();
                }
            }
            JavaTypeTask::ArrayDimsLoop { arr_m, dims_m } => {
                self.step_array_dims_loop(arr_m, dims_m);
            }
            JavaTypeTask::ArrayDimAnns { arr_m, dims_m } => {
                self.step_array_dim_anns(arr_m, dims_m);
            }
            JavaTypeTask::TypeArgList { allows_diamond } => self.step_type_arg_list(allows_diamond),
            JavaTypeTask::TypeArgLoop {
                m,
                start,
                _depth,
                first,
            } => {
                self.step_type_arg_loop(m, start, _depth, first);
            }
            JavaTypeTask::TypeArg => self.step_type_arg(),
            JavaTypeTask::TypeArgWildcardAnns { m } => self.step_type_arg_wildcard_anns(m),
            JavaTypeTask::TypeArgFinish { m } => {
                if self.last_type.is_none() && !self.p.at_end() {
                    if lookahead::is_closing_angle(self.p.current()) || self.p.at(SyntaxKind::COMMA)
                    {
                        self.p.error_diagnostic(DiagnosticKind::JExpectedType);
                    } else {
                        self.p.error_and_bump_diagnostic(
                            DiagnosticKind::JUnexpectedInTypeArgumentList,
                        );
                    }
                }
                m.complete(self.p, SyntaxKind::TYPE_ARG);
            }
            JavaTypeTask::WildcardFinish { m } => {
                if self.last_type.is_none() && !self.p.at_end() {
                    if lookahead::is_closing_angle(self.p.current()) || self.p.at(SyntaxKind::COMMA)
                    {
                        self.p.error_diagnostic(DiagnosticKind::JExpectedType);
                    } else {
                        self.p
                            .error_and_bump_diagnostic(DiagnosticKind::JUnexpectedInWildcardType);
                    }
                }
                self.last_type = Some(m.complete(self.p, SyntaxKind::WILDCARD_TYPE));
            }
            JavaTypeTask::TypeList { kind, diag } => {
                let m = self.p.start();
                self.push_type(JavaTypeTask::TypeListLoop { m, kind, diag });
                self.push_type(JavaTypeTask::ParseType { with_dims: true });
            }
            JavaTypeTask::TypeListLoop { m, kind, diag } => {
                if self.last_type.is_none() {
                    self.p.error_after_previous(diag);
                }
                if self.p.eat(SyntaxKind::COMMA) {
                    self.push_type(JavaTypeTask::TypeListLoop { m, kind, diag });
                    self.push_type(JavaTypeTask::ParseType { with_dims: true });
                } else {
                    m.complete(self.p, kind);
                }
            }
        }
    }

    fn step_parse_type(&mut self, with_dims: bool) {
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) != SyntaxKind::INTERFACE_KW {
            let m = self.p.start();
            self.step_parse_type_anns_loop(m, with_dims);
            return;
        }
        if is_primitive_type(self.p.current()) {
            let base = parse_primitive_type(self.p);
            self.last_type = Some(base);
            if with_dims {
                self.start_dims_after_last_type();
            }
        } else if self.p.at(SyntaxKind::IDENT) {
            if self.p.current_text() == "var" {
                let m = self.p.start();
                self.p.bump();
                self.push_type(JavaTypeTask::FinishDims { with_dims });
                if self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p) {
                    self.push_type(JavaTypeTask::VarTypeFinish { m });
                    self.push_type(JavaTypeTask::TypeArgList {
                        allows_diamond: false,
                    });
                } else {
                    self.last_type = Some(m.complete(self.p, SyntaxKind::VAR_TYPE));
                }
            } else {
                let m = self.p.start();
                self.push_type(JavaTypeTask::FinishDims { with_dims });
                self.push_type(JavaTypeTask::ClassType {
                    m,
                    allows_diamond: !with_dims,
                });
            }
        } else {
            self.last_type = None;
        }
    }

    fn step_parse_type_anns_loop(&mut self, m: Marker, with_dims: bool) {
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) != SyntaxKind::INTERFACE_KW {
            self.push_type(JavaTypeTask::ParseTypeAnnsLoop { m, with_dims });
            self.push_ann(AnnTask::ParseAnnotation);
            return;
        }
        if is_primitive_type(self.p.current()) {
            self.p.bump();
            let base = m.complete(self.p, SyntaxKind::PRIMITIVE_TYPE);
            self.last_type = Some(base);
            if with_dims {
                self.start_dims_after_last_type();
            }
        } else if self.p.at(SyntaxKind::IDENT) && self.p.current_text() != "var" {
            self.push_type(JavaTypeTask::FinishDims { with_dims });
            self.push_type(JavaTypeTask::ClassType {
                m,
                allows_diamond: !with_dims,
            });
        } else {
            m.abandon(self.p);
            self.last_type = None;
        }
    }

    pub(super) fn start_dims_after_last_type(&mut self) {
        let Some(base) = self.last_type else {
            return;
        };
        if (self.p.at(SyntaxKind::L_BRACKET) && self.p.nth(1) == SyntaxKind::R_BRACKET)
            || (self.p.at(SyntaxKind::AT) && is_array_annotation_prefix(self.p))
        {
            let arr_m = base.precede(self.p);
            let dims_m = self.p.start();
            self.step_array_dims_loop(arr_m, dims_m);
        }
    }

    fn step_array_dims_loop(&mut self, arr_m: Marker, dims_m: Marker) {
        if (self.p.at(SyntaxKind::L_BRACKET) && self.p.nth(1) == SyntaxKind::R_BRACKET)
            || (self.p.at(SyntaxKind::AT) && is_array_annotation_prefix(self.p))
        {
            self.step_array_dim_anns(arr_m, dims_m);
            return;
        }
        dims_m.complete(self.p, SyntaxKind::DIMENSIONS);
        self.last_type = Some(arr_m.complete(self.p, SyntaxKind::ARRAY_TYPE));
    }

    fn step_array_dim_anns(&mut self, arr_m: Marker, dims_m: Marker) {
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) != SyntaxKind::INTERFACE_KW {
            self.push_type(JavaTypeTask::ArrayDimAnns { arr_m, dims_m });
            self.push_ann(AnnTask::ParseAnnotation);
            return;
        }
        if self.p.at(SyntaxKind::L_BRACKET) && self.p.nth(1) == SyntaxKind::R_BRACKET {
            self.p.bump();
            self.p.bump();
            self.push_type(JavaTypeTask::ArrayDimsLoop { arr_m, dims_m });
        } else {
            dims_m.complete(self.p, SyntaxKind::DIMENSIONS);
            self.last_type = Some(arr_m.complete(self.p, SyntaxKind::ARRAY_TYPE));
        }
    }

    fn step_class_type(&mut self, m: Marker, allows_diamond: bool) {
        declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
        self.push_class_type_next(m, allows_diamond);
    }

    fn push_class_type_next(&mut self, m: Marker, allows_diamond: bool) {
        let has_args = self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p);
        let after_diamond = allows_diamond && has_args && self.p.nth(1) == SyntaxKind::GT;
        self.push_type(JavaTypeTask::ClassTypeNext {
            m,
            allows_diamond,
            after_diamond,
        });
        if has_args {
            self.push_type(JavaTypeTask::TypeArgList { allows_diamond });
        }
    }

    fn step_class_type_next(&mut self, m: Marker, allows_diamond: bool, after_diamond: bool) {
        if self.p.at(SyntaxKind::DOT)
            && (self.p.nth(1) == SyntaxKind::IDENT || self.p.nth(1) == SyntaxKind::AT)
        {
            if after_diamond {
                self.p.error_diagnostic(DiagnosticKind::JExpectedType);
            }
            self.p.bump();
            self.step_class_type_dot_anns(m, allows_diamond);
            return;
        }
        self.last_type = Some(m.complete(self.p, SyntaxKind::CLASS_TYPE));
    }

    fn step_class_type_dot_anns(&mut self, m: Marker, allows_diamond: bool) {
        if self.p.at(SyntaxKind::AT) {
            self.push_type(JavaTypeTask::ClassTypeDotAnns { m, allows_diamond });
            self.push_ann(AnnTask::ParseAnnotation);
            return;
        }
        declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
        self.push_class_type_next(m, allows_diamond);
    }

    fn step_type_arg_list(&mut self, allows_diamond: bool) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p
                .depth_exceeded_in_angles(DiagnosticKind::JInternalLimit);
            return;
        };
        debug_assert!(self.p.at(SyntaxKind::LT));
        let start = self.p.current_pos();
        let m = self.p.start();
        self.p.bump(); // '<'
        if self.p.at(SyntaxKind::GT) && allows_diamond {
            expect_closing_angle(self.p);
            m.complete(self.p, SyntaxKind::TYPE_ARG_LIST);
        } else {
            self.push_type(JavaTypeTask::TypeArgLoop {
                m,
                start,
                _depth,
                first: false,
            });
            self.push_type(JavaTypeTask::TypeArg);
        }
    }

    fn step_type_arg_loop(&mut self, m: Marker, start: usize, _depth: DepthGuard, first: bool) {
        if !first && self.p.eat(SyntaxKind::COMMA) {
            self.push_type(JavaTypeTask::TypeArgLoop {
                m,
                start,
                _depth,
                first: false,
            });
            self.push_type(JavaTypeTask::TypeArg);
            return;
        }
        expect_closing_angle(self.p);
        if self.p.current_pos() > start {
            self.p.refuel();
        }
        m.complete(self.p, SyntaxKind::TYPE_ARG_LIST);
    }

    fn step_type_arg(&mut self) {
        let m = self.p.start();
        if self.p.at(SyntaxKind::AT)
            && self.p.nth(1) != SyntaxKind::INTERFACE_KW
            && lookahead::annotated_wildcard_ahead(self.p)
        {
            self.step_type_arg_wildcard_anns(m);
        } else {
            self.step_type_arg_body(m);
        }
    }

    fn step_type_arg_wildcard_anns(&mut self, m: Marker) {
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) != SyntaxKind::INTERFACE_KW {
            self.push_type(JavaTypeTask::TypeArgWildcardAnns { m });
            self.push_ann(AnnTask::ParseAnnotation);
        } else {
            self.step_type_arg_body(m);
        }
    }

    fn step_type_arg_body(&mut self, m: Marker) {
        if self.p.at(SyntaxKind::QUESTION) {
            let wm = self.p.start();
            self.p.bump(); // '?'
            if self.p.at(SyntaxKind::EXTENDS_KW) || self.p.at(SyntaxKind::SUPER_KW) {
                self.p.bump();
                self.push_type(JavaTypeTask::TypeArgFinish { m });
                self.push_type(JavaTypeTask::WildcardFinish { m: wm });
                self.push_type(JavaTypeTask::ParseType { with_dims: true });
            } else {
                if !self.p.at(SyntaxKind::GT)
                    && !self.p.at(SyntaxKind::GT_GT)
                    && !self.p.at(SyntaxKind::GT_GT_GT)
                    && !self.p.at(SyntaxKind::COMMA)
                    && !self.p.at_end()
                {
                    let err_m = self.p.start();
                    self.p
                        .error_diagnostic(DiagnosticKind::JUnexpectedInWildcardType);
                    if !(self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT) {
                        self.p.bump_any();
                    }
                    err_m.complete(self.p, SyntaxKind::ERROR);
                }
                wm.complete(self.p, SyntaxKind::WILDCARD_TYPE);
                m.complete(self.p, SyntaxKind::TYPE_ARG);
            }
        } else {
            self.push_type(JavaTypeTask::TypeArgFinish { m });
            self.push_type(JavaTypeTask::ParseType { with_dims: true });
        }
    }
}
