//! verdict: kotlinc 2.4.20 reject h=8e1cd4703e513e4f NO_ELSE_IN_WHEN@14:11 NO_ELSE_IN_WHEN@19:16 NO_ELSE_IN_WHEN@24:32 UNRESOLVED_REFERENCE@25:5
//! tests: K22006 condition-that-resolves-to-nothing
// ===== file: Shapes.kt =====
package p

sealed interface Shape
object Dot : Shape
class Box : Shape
// ===== file: Use.kt =====
package p

val origin: Shape = Dot

val top = when (origin) { //~ K22006 top-level-initializer
    Dot -> 0
}

class Holder(shape: Shape) {
    val size = when (shape) { //~ K22006 property-initializer
        is Box -> 1
    }
}

fun unresolved(shape: Shape) = when (shape) {
    missing() -> 0 //~ K06004
    Dot -> 1
}

fun covered(shape: Shape) = when (shape) {
    Dot -> 0
    is Box -> 1
}
