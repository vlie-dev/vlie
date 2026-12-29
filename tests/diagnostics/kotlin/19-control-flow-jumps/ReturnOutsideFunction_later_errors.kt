//! verdict: kotlinc 2.4.20 reject h=6620034cfc2ee571 RETURN_NOT_ALLOWED@6:22 INITIALIZER_TYPE_MISMATCH@7:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

object O {
    init { if (true) return } //~ K19003 later-errors
    val x: Int = "" //~ K08001
}
