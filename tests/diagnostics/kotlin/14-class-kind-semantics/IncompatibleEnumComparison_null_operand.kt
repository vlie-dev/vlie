//! expect: none
//! tests: K14030 null-operand
enum class Color { RED, GREEN, BLUE }

fun compare(a: Color?): Boolean = a == null
