//! tests: K17007 unresolved-type
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun read(pair: Pair<Missing?, Int>) { //~ K06001
    if (pair.first != null) consume(pair.first)
}

fun consume(value: Any) = value
