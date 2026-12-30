//! verdict: kotlinc 2.4.20 reject h=55a401844e10369d TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@9:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@12:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@14:11 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@16:18 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@18:20 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@21:26 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@23:26 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@25:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@28:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@32:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@34:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@38:27 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@45:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@47:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@51:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@53:5 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@55:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@57:5 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@59:13 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@61:5 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@61:5
//! tests: K10001 call-into-cycle
//! tests: K10001 mutual-recursion
//! tests: K10001 reference-into-cycle
//! tests: K10001 self-recursion
// A callable reference has its function's return type in its own type, so
// kotlinc reports the reference, and a call of the function value it gives.
class V {
    fun mem() = a()
             // ^^^ K10001 call-into-cycle
}
fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun poisoned() = a()
              // ^^^ K10001 call-into-cycle
fun over(i: Int) = a()
                // ^^^ K10001 call-into-cycle
fun over(s: String) = 1
fun referencesItself() = ::referencesItself
                    // ^^^^^^^^^^^^^^^^^^^^ K10001 self-recursion
fun throughReference() = ::callsBack
                    // ^^^^^^^^^^^^^ K10001 mutual-recursion
fun callsBack() = throughReference()
             // ^^^^^^^^^^^^^^^^^^^^ K10001 mutual-recursion
fun reference() {
    println(::poisoned)
         // ^^^^^^^^^^ K10001 reference-into-cycle
}
fun members(v: V) {
    println(v::mem)
         // ^^^^^^ K10001 reference-into-cycle
    println(V::mem)
         // ^^^^^^ K10001 reference-into-cycle
}
fun selected() {
    val f: (Int) -> Any = ::over
                       // ^^^^^^ K10001 reference-into-cycle
    val g: (String) -> Any = ::over
    println(f)
    println(g)
}
fun local() {
    fun inner() = a()
               // ^^^ K10001 call-into-cycle
    println(::inner)
         // ^^^^^^^ K10001 reference-into-cycle
}
fun called(v: V) {
    val k = ::poisoned
         // ^^^^^^^^^^ K10001 reference-into-cycle
    k()
 // ^^^ K10001 reference-into-cycle
    val m = v::mem
         // ^^^^^^ K10001 reference-into-cycle
    m()
 // ^^^ K10001 reference-into-cycle
    val j = k
         // ^ K10001 reference-into-cycle
    j.invoke()
 // ^ K10001 reference-into-cycle
 // ^^^^^^^^^^ K10001 reference-into-cycle
    println(1)
}
