//! verdict: kotlinc 2.4.20 reject h=23f571ac833feae7 RECURSION_IN_INLINE@6:13 NON_VARARG_SPREAD@10:27 ARGUMENT_TYPE_MISMATCH@10:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
class Host
inline fun Host.loop() {
    apply { loop() } //~ K11001
}
fun nonTrailing(vararg values: Int, tail: Int) {}
fun spread(xs: IntArray) {
    nonTrailing(1, tail = *xs) //~ K11008
}
