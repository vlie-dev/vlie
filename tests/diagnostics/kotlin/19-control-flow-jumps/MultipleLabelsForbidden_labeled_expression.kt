//! verdict: kotlinc 2.4.20 reject h=29b19b32744d5d63 MULTIPLE_LABELS_ARE_FORBIDDEN@6:13
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(): Int {
    val x = a@ b@ 1 //~ K19007 labeled-expression
    return x
}
