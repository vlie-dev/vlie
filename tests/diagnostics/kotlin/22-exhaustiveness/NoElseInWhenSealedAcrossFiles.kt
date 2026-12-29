//! verdict: kotlinc 2.4.20 reject h=6fb058f501b47d34 NO_ELSE_IN_WHEN@13:11 NO_ELSE_IN_WHEN@18:16 NO_ELSE_IN_WHEN@23:32 UNRESOLVED_REFERENCE@24:5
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

fun unresolved(shape: Shape) = when (shape) { //~ K22006 condition-that-resolves-to-nothing
    missing() -> 0 //~ K06004
    Dot -> 1
}

fun covered(shape: Shape) = when (shape) {
    Dot -> 0
    is Box -> 1
}
