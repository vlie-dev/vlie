//! verdict: kotlinc 2.4.20 reject h=ac4e727a8383dd20 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@3:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@5:11
//! tests: K10001 mutual-recursion
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
