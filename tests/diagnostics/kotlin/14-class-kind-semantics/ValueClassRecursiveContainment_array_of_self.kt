//! tests: K14025 array-of-self
//! expect: none
@JvmInline
value class A(val a: Array<A>)
