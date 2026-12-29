//! verdict: kotlinc 2.4.20 reject h=23052546eb497c95 IMPLICIT_NOTHING_PROPERTY_TYPE@6:9 RETURN_NOT_ALLOWED@6:19
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class C {
    val x = run { return } //~ K19003 member-property
}
