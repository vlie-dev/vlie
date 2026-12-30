//! verdict: kotlinc 2.4.20 reject h=020b13923aeb898e MULTIPLE_LABELS_ARE_FORBIDDEN@6:5 INITIALIZER_TYPE_MISMATCH@7:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

fun f(c: Boolean) {
    a@ b@ while (c) { break } //~ K19007 later-errors
    val x: Int = "" //~ K08001
}
