//! expect: none
// ===== file: shapes/Shape.kt =====
// MODULE: shapes
package shapes

sealed class Shape

// ===== file: shapes/Circle.kt =====
// MODULE: shapes
package shapes

class Circle : Shape()
