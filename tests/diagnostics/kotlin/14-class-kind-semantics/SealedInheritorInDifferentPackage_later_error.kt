// ===== file: shapes/Shape.kt =====
package shapes

sealed class Shape

// ===== file: other/Circle.kt =====
package other

import shapes.Shape

class Circle : Shape() //~ K14028 later-error

fun after() {
    missing() //~ K06004
}
