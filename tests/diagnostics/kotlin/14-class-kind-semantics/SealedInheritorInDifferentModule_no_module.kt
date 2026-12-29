//! expect: none
//! tests: K14036 no-module
// ===== file: shapes/Shape.kt =====
package shapes

sealed class Shape

// ===== file: shapes/Circle.kt =====
package shapes

class Circle : Shape()
