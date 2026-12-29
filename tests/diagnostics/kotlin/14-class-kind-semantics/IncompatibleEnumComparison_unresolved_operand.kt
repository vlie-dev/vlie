//! tests: K14030 unresolved-operand
enum class A { X }

fun f(a: A, b: Missing) = a == b //~ K06001
