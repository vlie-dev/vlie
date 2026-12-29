//! verdict: kotlinc 2.4.20 reject h=f9908b4d27c032b4 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@4:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@6:11
//! tests: K10001 mutual-recursion
// ===== file: A.kt =====
fun a() = b()
// ===== file: B.kt =====
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
