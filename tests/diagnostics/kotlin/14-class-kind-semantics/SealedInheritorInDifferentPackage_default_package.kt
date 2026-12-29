// ===== file: shapes/Shape.kt =====
package shapes

sealed class Shape

// ===== file: Circle.kt =====
import shapes.Shape

class Circle : Shape() //~ K14028 default-package
