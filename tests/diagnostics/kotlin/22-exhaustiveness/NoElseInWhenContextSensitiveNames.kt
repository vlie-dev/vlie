//! options: -Xcontext-sensitive-resolution
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
enum class E { A, B }
sealed class Shape {
    object Dot : Shape()
    class Box : Shape()
}

fun entry(e: E): Int = when (e) { //~ K22006 context-sensitive-missing-entry
    A -> 1
}
fun subclass(s: Shape): Int = when (s) { //~ K22006 context-sensitive-missing-subclass
    is Box -> 1
}
fun compared(e: E): Int {
    if (e != A) return 0
    return when (e) { //~ K22006 context-sensitive-missing-after-comparison
        B -> 2
    }
}
