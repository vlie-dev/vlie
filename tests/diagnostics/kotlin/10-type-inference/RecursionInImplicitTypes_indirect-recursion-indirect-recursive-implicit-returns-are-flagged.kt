//! verdict: kotlinc 2.4.20 reject h=fbf418df2ad61edb TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@3:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@5:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@7:11
//! tests: K10001 indirect-recursion
fun a() = b()
     // ^^^^^ K10001 indirect-recursion
fun b() = c()
     // ^^^^^ K10001 indirect-recursion
fun c() = a()
     // ^^^^^ K10001 indirect-recursion
