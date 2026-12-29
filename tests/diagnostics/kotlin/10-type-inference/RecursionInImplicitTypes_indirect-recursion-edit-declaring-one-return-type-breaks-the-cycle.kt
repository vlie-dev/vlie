//! verdict: kotlinc 2.4.20 reject h=47299a01c56164a9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@4:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@6:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@8:11
//! tests: K10001 indirect-recursion
// ===== file: A.kt =====
fun a() = b()
// ===== file: B.kt =====
fun b() = c()
// ===== file: C.kt =====
fun c() = a()
     // ^^^^^ K10001 indirect-recursion
// ===== after edit: A.kt =====
fun a(): Int = b()
// ===== after edit: A.kt =====
fun a() = b()
