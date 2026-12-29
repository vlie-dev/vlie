//! verdict: kotlinc 2.4.20 reject h=1381ec2c2e7f0a21 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@4:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@6:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@8:16
//! tests: K10001 call-into-cycle
// ===== file: A.kt =====
fun a() = b()
// ===== file: B.kt =====
fun b() = a()
// ===== file: Caller.kt =====
fun d(): Int = a()
            // ^^^ K10001 call-into-cycle
// ===== after edit: A.kt =====
fun a(): Int = b()
