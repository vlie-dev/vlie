//! verdict: kotlinc 2.4.20 reject h=04b49a52218d10d8 RETURN_NOT_ALLOWED@7:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f() {
    class C {
        init { return } //~ K19003 local-class-init
    }
}
