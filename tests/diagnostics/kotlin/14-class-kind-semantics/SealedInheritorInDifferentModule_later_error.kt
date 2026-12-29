// ===== file: shapes/Shape.kt =====
// MODULE: shapes
package shapes

sealed class Shape

// ===== file: shapes/Circle.kt =====
// MODULE: other-module
package shapes

class Circle : Shape() //~ K14036 later-error

fun after() {
    missing() //~ K06004
}
