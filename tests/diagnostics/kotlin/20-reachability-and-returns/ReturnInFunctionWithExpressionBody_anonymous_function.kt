// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
val pick = fun(x: Int) = if (x > 0) return 1 else 0 //~ K20002 anonymous-function

val typed = fun(x: Int): Int = if (x > 0) return 1 else 0
