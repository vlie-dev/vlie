//! options: -Xcontext-sensitive-resolution
//! tests: K06001 context-sensitive-tested-type
//! verdict: kotlinc 2.5.0 reject h=b61fb8cb5778fb18 UNRESOLVED_REFERENCE@20:8 UNRESOLVED_REFERENCE@23:23
// ===== file: shapes.kts =====
// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
sealed class Shape {
    class Box : Shape()
    class Dot : Shape()
}
class Other {
    class Nested
}

val shape: Shape = Shape.Box()
val box = shape is Box
if (shape !is Dot) println(box)
val kind = when (shape) {
    is Box -> 1
    is Nested -> 2 //~ K06001 context-sensitive-tested-type
    else -> 3
}
val nested = shape is Nested //~ K06001 context-sensitive-tested-type
