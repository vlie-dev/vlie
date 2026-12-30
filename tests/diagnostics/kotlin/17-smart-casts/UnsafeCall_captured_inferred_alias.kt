//! verdict: kotlinc 2.5.0 reject h=6f9abd03d0d26872 UNSAFE_CALL@10:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// A type-preserving closure write still breaks the copy's identity.
fun f(p: Int?): Int {
    var x = p
    class Change {
        fun set(n: Int) { x = n }
    }
    if (x != null) return x.inc()
    //                    ^ K12004 captured-inferred-alias
    Change().set(1)
    return 0
}
