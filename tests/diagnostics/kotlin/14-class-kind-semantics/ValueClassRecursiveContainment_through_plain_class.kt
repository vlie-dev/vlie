//! expect: none
//! tests: K14025 through-plain-class
@JvmInline
value class A(val b: B)

class B(val a: A)
