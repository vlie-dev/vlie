// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

mod cases {
    use vlie_syntax_check_java::modifier::{DeclContext, allowed_modifiers};
    use vlie_syntax_kind::SyntaxKind;

    /// ADR-0391 outcome 1: every declaration kind that carries modifiers has
    /// a row in every context it can appear in.
    #[test]
    fn modifier_table_has_a_row_for_every_declaration_kind() {
        use DeclContext::*;
        let contexts = [
            TopLevel,
            ClassMember,
            EnumMember,
            InterfaceMember,
            AnnotationMember,
            Local,
        ];
        for kind in [
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::ANNOTATION_DECL,
            SyntaxKind::PARAM,
            SyntaxKind::RECORD_COMPONENT,
        ] {
            for context in contexts {
                assert!(
                    allowed_modifiers(kind, context).is_some(),
                    "{kind:?} in {context:?}"
                );
            }
        }
        for kind in [
            SyntaxKind::METHOD_DECL,
            SyntaxKind::CONSTRUCTOR_DECL,
            SyntaxKind::FIELD_DECL,
        ] {
            for context in [ClassMember, EnumMember, InterfaceMember, AnnotationMember] {
                assert!(
                    allowed_modifiers(kind, context).is_some(),
                    "{kind:?} in {context:?}"
                );
            }
        }
    }
}
