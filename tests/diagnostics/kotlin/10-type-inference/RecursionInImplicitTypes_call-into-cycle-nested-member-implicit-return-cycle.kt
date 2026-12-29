//! verdict: kotlinc 2.4.20 reject h=20a7f488b6160a08 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@4:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@6:15 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@10:17 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@10:19 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@16:25 TYPECHECKER_HAS_RUN_INTO_RECURSIVE_PROBLEM@18:26
//! tests: K10001 call-into-cycle
//! tests: K10001 mutual-recursion
fun loopA() = loopB()
         // ^^^^^^^^^ K10001 mutual-recursion
fun loopB() = loopA()
         // ^^^^^^^^^ K10001 mutual-recursion
class C {
    companion object {
        fun m() { loopA() }
                //^^^^^^^ K10001 call-into-cycle
             // ^ K10001 call-into-cycle
    }
    class Nested {
        companion object {
            fun cyc() = cyc2()
                   // ^^^^^^^^ K10001 mutual-recursion
            fun cyc2() = cyc()
                    // ^^^^^^^ K10001 mutual-recursion
        }
    }
}
