//! tests: K08001 safe-cast-alias
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3d064cf9070d691a
typealias Name = String

fun isName(x: Any) = x is Name

fun toName(x: Any) = x as Name

fun toNameOrNull(x: Any) = x as? Name
