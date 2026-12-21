//! expect: none
@JvmInline
value class A(val b: B)

class B(val a: A)
