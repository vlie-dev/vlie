//! options: -Xcontext-sensitive-resolution
//! tests: K06001 context-sensitive-tested-type
//! verdict: kotlinc 2.4.20 reject h=dab43dc26868a13c UNRESOLVED_REFERENCE@17:8 UNRESOLVED_REFERENCE@20:39 UNRESOLVED_REFERENCE@21:43
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
sealed class Shape {
    class Box : Shape()
    class Dot : Shape()
}
class Other {
    class Nested
}

fun nested(s: Shape): Boolean = s is Box || s !is Dot
fun entry(s: Shape): Int = when (s) {
    is Box -> 1
    is Nested -> 2 //~ K06001 context-sensitive-tested-type
    else -> 3
}
fun checked(s: Shape): Boolean = s is Missing //~ K06001 context-sensitive-tested-type
fun argument(s: Any): Boolean = s is List<Box> //~ K06001 context-sensitive-tested-type
val property: (Shape) -> Boolean = { it is Dot }
