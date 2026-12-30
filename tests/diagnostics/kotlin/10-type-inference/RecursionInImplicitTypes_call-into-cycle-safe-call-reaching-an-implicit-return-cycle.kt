//! verdict: kotlinc 2.4.20 reject h=e3df136a11c9a78f TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@4:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@6:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@8:20 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@11:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@14:26 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@16:5 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@18:5
//! tests: K10001 call-into-cycle
//! tests: K10001 mutual-recursion
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun String.ext() = a()
                // ^^^ K10001 call-into-cycle
class V {
    fun m() = a()
           // ^^^ K10001 call-into-cycle
}
fun k(s: String?, v: V?) {
                      // ^ K10001 call-into-cycle
    s?.ext()
 // ^^^^^^^^ K10001 call-into-cycle
    v?.m()
 // ^^^^^^ K10001 call-into-cycle
}
