// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Explicit heap-backed stack driver for Java type parsing (`REQ-9889`).
//!
//! Deeply nested generic type arguments (`L<L<...>>`) and wildcard bounds
//! (`? extends L<...>`) execute on a heap `Vec<JavaTypeTask>` instead of
//! recursing on the native call stack. Each `<...>` type argument list holds a
//! [`vlie_common::depth::DepthGuard`] on its heap frame so `MAX_DEPTH` bounds
//! CST depth deterministically without charging flat types.

use vlie_common::SyntaxKind;
use vlie_common::depth::DepthGuard;

use super::*;
use crate::parser::diagnostic::DiagnosticKind;
use crate::parser::marker::{CompletedMarker, Marker};

enum JavaTypeTask {
    ParseType {
        annotation: fn(&mut Parser),
        with_dims: bool,
    },
    FinishDims {
        with_dims: bool,
    },
    ClassType {
        m: Marker,
    },
    ClassTypeNext {
        m: Marker,
    },
    VarTypeFinish {
        m: Marker,
    },
    TypeArgList,
    TypeArgLoop {
        m: Marker,
        /// Whether the type that takes this list may take a diamond too.
        diamond: bool,
        _depth: DepthGuard,
    },
    TypeArgFinish {
        m: Marker,
    },
    WildcardFinish {
        m: Marker,
    },
}

const _: () = assert!(size_of::<JavaTypeTask>() <= 48);

struct JavaTypeDriver<'a, 't> {
    p: &'a mut Parser<'t>,
    tasks: Vec<JavaTypeTask>,
    last_type: Option<CompletedMarker>,
    /// Whether the type being read may take a diamond, `<>`, as the one after
    /// `new` does (JLS 15.9). None of its type arguments may.
    diamond: bool,
    /// Whether the last type argument list was a diamond, which ends the type.
    after_diamond: bool,
}

/// Parse the type after `new`, without array dimensions.
pub(crate) fn run_parse_created_type(p: &mut Parser) -> Option<CompletedMarker> {
    let mut d = JavaTypeDriver {
        p,
        tasks: Vec::with_capacity(8),
        last_type: None,
        diamond: true,
        after_diamond: false,
    };
    d.tasks.push(JavaTypeTask::ParseType {
        annotation: parse_type_annotation,
        with_dims: false,
    });
    d.run();
    d.last_type
}

pub(crate) fn run_parse_type(
    p: &mut Parser,
    annotation: fn(&mut Parser),
) -> Option<CompletedMarker> {
    let mut d = JavaTypeDriver {
        p,
        tasks: Vec::with_capacity(8),
        last_type: None,
        diamond: false,
        after_diamond: false,
    };
    d.tasks.push(JavaTypeTask::ParseType {
        annotation,
        with_dims: true,
    });
    d.run();
    d.last_type
}

pub(crate) fn run_parse_class_type(p: &mut Parser) -> CompletedMarker {
    let mut d = JavaTypeDriver {
        p,
        tasks: Vec::with_capacity(8),
        last_type: None,
        diamond: false,
        after_diamond: false,
    };
    let m = d.p.start();
    d.tasks.push(JavaTypeTask::ClassType { m });
    d.run();
    d.last_type
        .expect("invariant: ClassType always completes a CLASS_TYPE marker")
}

pub(crate) fn run_parse_type_arg_list(p: &mut Parser) {
    let mut d = JavaTypeDriver {
        p,
        tasks: Vec::with_capacity(8),
        last_type: None,
        diamond: false,
        after_diamond: false,
    };
    d.tasks.push(JavaTypeTask::TypeArgList);
    d.run();
}

/// Whether the current token ends a type argument.
fn ends_type_arg(p: &Parser) -> bool {
    p.at(SyntaxKind::COMMA) || lookahead::is_closing_angle(p.current())
}

impl JavaTypeDriver<'_, '_> {
    fn run(&mut self) {
        while let Some(task) = self.tasks.pop() {
            match task {
                JavaTypeTask::ParseType {
                    annotation,
                    with_dims,
                } => self.step_parse_type(annotation, with_dims),
                JavaTypeTask::FinishDims { with_dims } => {
                    if with_dims && let Some(base) = self.last_type {
                        self.last_type = Some(parse_dims_after(self.p, base));
                    }
                }
                JavaTypeTask::ClassType { m } => self.step_class_type(m),
                JavaTypeTask::ClassTypeNext { m } => self.step_class_type_next(m),
                JavaTypeTask::VarTypeFinish { m } => {
                    self.last_type = Some(m.complete(self.p, SyntaxKind::VAR_TYPE));
                }
                JavaTypeTask::TypeArgList => self.step_type_arg_list(),
                JavaTypeTask::TypeArgLoop { m, diamond, _depth } => {
                    self.step_type_arg_loop(m, diamond, _depth);
                }
                JavaTypeTask::TypeArgFinish { m } => {
                    if self.last_type.is_none() && !self.p.at_end() {
                        if ends_type_arg(self.p) {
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
                        if ends_type_arg(self.p) {
                            self.p.error_diagnostic(DiagnosticKind::JExpectedType);
                        } else {
                            self.p.error_and_bump_diagnostic(
                                DiagnosticKind::JUnexpectedInWildcardType,
                            );
                        }
                    }
                    self.last_type = Some(m.complete(self.p, SyntaxKind::WILDCARD_TYPE));
                }
            }
        }
    }

    fn step_parse_type(&mut self, annotation: fn(&mut Parser), with_dims: bool) {
        if self.p.at(SyntaxKind::AT) && self.p.nth(1) != SyntaxKind::INTERFACE_KW {
            let m = self.p.start();
            while self.p.at(SyntaxKind::AT) && self.p.nth(1) != SyntaxKind::INTERFACE_KW {
                annotation(self.p);
            }
            if is_primitive_or_void(self.p.current()) {
                self.p.bump();
                let base = m.complete(self.p, SyntaxKind::PRIMITIVE_TYPE);
                self.last_type = Some(if with_dims {
                    parse_dims_after(self.p, base)
                } else {
                    base
                });
            } else if self.p.at(SyntaxKind::IDENT) && self.p.current_text() != "var" {
                self.tasks.push(JavaTypeTask::FinishDims { with_dims });
                self.tasks.push(JavaTypeTask::ClassType { m });
            } else {
                m.abandon(self.p);
                self.last_type = None;
            }
            return;
        }
        if is_primitive_or_void(self.p.current()) {
            let base = parse_primitive_type(self.p);
            self.last_type = Some(if with_dims {
                parse_dims_after(self.p, base)
            } else {
                base
            });
        } else if self.p.at(SyntaxKind::IDENT) {
            if self.p.current_text() == "var" {
                let m = self.p.start();
                self.p.bump();
                self.tasks.push(JavaTypeTask::FinishDims { with_dims });
                if self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p) {
                    self.tasks.push(JavaTypeTask::VarTypeFinish { m });
                    self.tasks.push(JavaTypeTask::TypeArgList);
                } else {
                    self.last_type = Some(m.complete(self.p, SyntaxKind::VAR_TYPE));
                }
            } else {
                let m = self.p.start();
                self.tasks.push(JavaTypeTask::FinishDims { with_dims });
                self.tasks.push(JavaTypeTask::ClassType { m });
            }
        } else {
            self.last_type = None;
        }
    }

    fn step_class_type(&mut self, m: Marker) {
        crate::parser::java::declarations::parse_name_ref(self.p, DiagnosticKind::JExpectedIdent);
        self.tasks.push(JavaTypeTask::ClassTypeNext { m });
        if self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p) {
            self.tasks.push(JavaTypeTask::TypeArgList);
        }
    }

    fn step_class_type_next(&mut self, m: Marker) {
        while self.p.at(SyntaxKind::DOT)
            && (self.p.nth(1) == SyntaxKind::IDENT || self.p.nth(1) == SyntaxKind::AT)
        {
            if std::mem::take(&mut self.after_diamond) {
                // `new Outer<>.Inner()`: javac reads no segment after a diamond.
                self.p.error_diagnostic(DiagnosticKind::JExpectedType);
            }
            self.p.bump(); // '.'
            while self.p.at(SyntaxKind::AT) {
                parse_type_annotation(self.p);
            }
            crate::parser::java::declarations::parse_name_ref(
                self.p,
                DiagnosticKind::JExpectedIdent,
            );
            if self.p.at(SyntaxKind::LT) && lookahead::type_args_ahead(self.p) {
                self.tasks.push(JavaTypeTask::ClassTypeNext { m });
                self.tasks.push(JavaTypeTask::TypeArgList);
                return;
            }
        }
        self.last_type = Some(m.complete(self.p, SyntaxKind::CLASS_TYPE));
    }

    fn step_type_arg_list(&mut self) {
        let Some(_depth) = vlie_common::depth::enter() else {
            self.p.depth_exceeded(DiagnosticKind::JInternalLimit);
            return;
        };
        debug_assert!(self.p.at(SyntaxKind::LT));
        let m = self.p.start();
        self.p.bump(); // '<'
        if self.p.at(SyntaxKind::GT) && self.diamond {
            expect_closing_angle(self.p);
            m.complete(self.p, SyntaxKind::TYPE_ARG_LIST);
            self.after_diamond = true;
        } else {
            let diamond = std::mem::replace(&mut self.diamond, false);
            self.tasks
                .push(JavaTypeTask::TypeArgLoop { m, diamond, _depth });
            self.push_type_arg();
        }
    }

    fn step_type_arg_loop(&mut self, m: Marker, diamond: bool, _depth: DepthGuard) {
        if self.p.eat(SyntaxKind::COMMA) {
            self.tasks
                .push(JavaTypeTask::TypeArgLoop { m, diamond, _depth });
            self.push_type_arg();
            return;
        }
        expect_closing_angle(self.p);
        m.complete(self.p, SyntaxKind::TYPE_ARG_LIST);
        self.diamond = diamond;
    }

    fn push_type_arg(&mut self) {
        let m = self.p.start();
        if self.p.at(SyntaxKind::AT) && lookahead::annotated_wildcard_ahead(self.p) {
            while self.p.at(SyntaxKind::AT) && self.p.nth(1) != SyntaxKind::INTERFACE_KW {
                parse_type_annotation(self.p);
            }
        }
        if self.p.at(SyntaxKind::QUESTION) {
            let wm = self.p.start();
            self.p.bump(); // '?'
            if self.p.at(SyntaxKind::EXTENDS_KW) || self.p.at(SyntaxKind::SUPER_KW) {
                self.p.bump();
                self.tasks.push(JavaTypeTask::TypeArgFinish { m });
                self.tasks.push(JavaTypeTask::WildcardFinish { m: wm });
                self.tasks.push(JavaTypeTask::ParseType {
                    annotation: parse_type_annotation,
                    with_dims: true,
                });
            } else {
                if !ends_type_arg(self.p) && !self.p.at_end() {
                    let em = self.p.start();
                    if self.p.at(SyntaxKind::AT) && self.p.nth(1) == SyntaxKind::IDENT {
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedInWildcardType);
                        crate::parser::java::declarations::parse_annotation(self.p);
                    } else {
                        self.p
                            .error_diagnostic(DiagnosticKind::JUnexpectedInWildcardType);
                        self.p.bump_any();
                    }
                    em.complete(self.p, SyntaxKind::ERROR);
                }
                wm.complete(self.p, SyntaxKind::WILDCARD_TYPE);
                m.complete(self.p, SyntaxKind::TYPE_ARG);
            }
        } else {
            self.tasks.push(JavaTypeTask::TypeArgFinish { m });
            self.tasks.push(JavaTypeTask::ParseType {
                annotation: parse_type_annotation,
                with_dims: true,
            });
        }
    }
}
