// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Counter

operator fun Counter.dec(amount: Int, step: Int): Counter = this
operator fun Counter.unaryMinus(amount: Int): Counter = this //~ K18002 unary-parameter-count
operator fun Counter.not(x: Boolean): Boolean = x //~ K18002 unary-parameter-count
