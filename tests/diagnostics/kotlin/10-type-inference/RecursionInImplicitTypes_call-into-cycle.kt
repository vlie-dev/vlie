//! verdict: kotlinc 2.4.20 reject h=d264fdc2b3ea1390 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@6:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@8:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@11:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@20:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@24:21 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@27:32 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@30:16 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@30:18 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@34:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@36:20 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@38:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@43:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@45:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@48:23 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@48:25 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@53:8 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@55:9 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@58:7 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@63:25
//! tests: K10001 call-into-cycle
//! tests: K10001 mutual-recursion
package forms

fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
open class Helper {
    fun s() = a()
           // ^^^ K10001 call-into-cycle
}
open class Base {
    companion object {
        fun inherited() = 1
    }
}
class C : Base() {
    fun d() = a()
           // ^^^ K10001 call-into-cycle
    fun ok() = 1
    fun p() = ok()
    fun methods() { d(); p() }
                 // ^^^ K10001 call-into-cycle
    companion object : Helper()
    fun companions() { println(s()) }
                            // ^^^ K10001 call-into-cycle
}
fun packaged() { forms.a() }
              // ^^^^^^^^^ K10001 call-into-cycle
            // ^ K10001 call-into-cycle
fun locals(): Int {
    fun first() = a()
               // ^^^ K10001 call-into-cycle
    fun second() = first()
                // ^^^^^^^ K10001 call-into-cycle
    println(second())
         // ^^^^^^^^ K10001 call-into-cycle
    return 1
}
fun blocks(flag: Boolean) {
    if (flag) {
           // ^ K10001 call-into-cycle
        a()
     // ^^^ K10001 call-into-cycle
    }
    val x = if (flag) { a() } else { 1 }
                     // ^^^ K10001 call-into-cycle
                   // ^ K10001 call-into-cycle
}
fun loops(flag: Boolean) {
    do {
    // ^ K10001 call-into-cycle
        a()
     // ^^^ K10001 call-into-cycle
    } while (flag)
    { a() }
   // ^^^ K10001 call-into-cycle
    println(1)
}
fun lambdas() {
    listOf(1).forEach { a() }
                     // ^^^ K10001 call-into-cycle
    println(1)
}
fun acyclic() {
    fun one() = 1
    one()
}
