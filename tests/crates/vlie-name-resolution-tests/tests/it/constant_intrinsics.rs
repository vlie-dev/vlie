// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_constant_evaluation::kotlin_intrinsics::{string_intrinsic_unary, trim_margin};
use vlie_salsa::JvmString;
use vlie_type_model::constant::Constant;

#[test]
fn trim_and_case_intrinsics_preserve_lone_utf16_surrogates() {
    let lone_high: u16 = 0xD83D;
    let space = u16::from(b' ');
    let nl = u16::from(b'\n');
    let bar = u16::from(b'|');
    let lower_a = u16::from(b'a');
    let upper_a = u16::from(b'A');

    let padded =
        Constant::String(JvmString::from_units(&[space, lone_high, lower_a, space]).into());
    assert_eq!(
        string_intrinsic_unary("trim", &padded),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, lower_a]).into()
        ))
    );
    assert_eq!(
        string_intrinsic_unary("trimStart", &padded),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, lower_a, space]).into()
        ))
    );
    assert_eq!(
        string_intrinsic_unary("trimEnd", &padded),
        Some(Constant::String(
            JvmString::from_units(&[space, lone_high, lower_a]).into()
        ))
    );
    assert_eq!(
        string_intrinsic_unary("uppercase", &padded),
        Some(Constant::String(
            JvmString::from_units(&[space, lone_high, upper_a, space]).into()
        ))
    );
    assert_eq!(
        string_intrinsic_unary(
            "lowercase",
            &Constant::String(JvmString::from_units(&[lone_high, upper_a]).into())
        ),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, lower_a]).into()
        ))
    );

    let indented = Constant::String(
        JvmString::from_units(&[nl, space, space, lone_high, nl, space, space, lower_a, nl]).into(),
    );
    assert_eq!(
        string_intrinsic_unary("trimIndent", &indented),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, nl, lower_a]).into()
        ))
    );

    let margined = JvmString::from_units(&[nl, space, bar, lone_high, nl, space, bar, lower_a, nl]);
    assert_eq!(
        trim_margin(&margined, &JvmString::from("|")),
        Some(Constant::String(
            JvmString::from_units(&[lone_high, nl, lower_a]).into()
        ))
    );
}

