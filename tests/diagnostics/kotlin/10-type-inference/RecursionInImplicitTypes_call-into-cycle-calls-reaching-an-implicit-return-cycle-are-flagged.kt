//! verdict: kotlinc 2.4.20 reject h=075a6bad505d2a84 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@4:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@6:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@8:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@10:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@12:16 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@14:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@14:11
//! tests: K10001 call-into-cycle
//! tests: K10001 mutual-recursion
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun d() = a()
       // ^^^ K10001 call-into-cycle
fun g() = d()
       // ^^^ K10001 call-into-cycle
fun e(): Int = a()
            // ^^^ K10001 call-into-cycle
fun h() { a() }
       // ^^^ K10001 call-into-cycle
     // ^ K10001 call-into-cycle
