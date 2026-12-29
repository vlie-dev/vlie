//! options: -Xcontext-sensitive-resolution
//! expect: none
//! tests: K22006 context-sensitive-names
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
enum class E { A, B }
typealias Alias = E
sealed class Shape {
    object Dot : Shape()
    class Box : Shape()
    sealed class Group : Shape() { object One : Group() }
}
typealias ShapeAlias = Shape

fun entries(e: E): Int = when (e) { A -> 1; B -> 2 }
fun listed(e: Alias): Int = when (e) { A, B -> 2 }
fun nullable(e: E?): Int = when (e) { A -> 1; B -> 2; null -> 3 }
fun bound(e: E): Int = when (val v = e) { A -> 1; B -> 2 }
fun <T : E> generic(t: T): Int = when (t) { A -> 1; B -> 2 }
fun cast(x: Any): Int {
    if (x !is E) return 0
    return when (x) { A -> 1; B -> 2 }
}
fun nested(e: E, f: E): Int = when (e) {
    A -> when (f) { A -> 1; B -> 2 }
    B -> 3
}
fun subclasses(s: Shape): Int = when (s) { Dot -> 1; is Box -> 2; is Group -> 3 }
fun aliased(s: ShapeAlias): Int = when (s) { is Dot -> 1; is Box -> 2; is Group -> 3 }
fun compared(e: E): Int {
    if (e == A) return 0
    return when (e) { B -> 2 }
}
fun comparedInWhen(e: E): Int = when {
    e == A -> 1
    else -> when (e) { B -> 2 }
}
fun checked(s: Shape): Int {
    if (s is Box || s is Group) return 0
    return when (s) { Dot -> 1 }
}
fun excluded(s: Shape): Int {
    if (s is Box) return 0
    if (s == Dot) return 0
    return when (s) { is Group -> 2 }
}
fun copied(e: E): Int {
    val copy = e
    if (copy == A) return 0
    return when (e) { B -> 2 }
}
