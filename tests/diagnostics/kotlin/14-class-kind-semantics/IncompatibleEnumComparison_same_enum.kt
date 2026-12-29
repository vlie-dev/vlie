//! expect: none
//! tests: K14030 same-enum
enum class Color { RED, GREEN, BLUE }

fun compare(a: Color, b: Color): Boolean = a == b
