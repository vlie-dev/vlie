//! tests: K14025 unresolved-parameter
@JvmInline
value class A(val a: Missing) //~ K06001
