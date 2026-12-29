//! verdict: kotlinc 2.4.20 reject h=72a6de4a0e3652f9 UNRESOLVED_REFERENCE@6:5
//! tests: K06007 invoke-user-class-no-invoke
class Plain

fun f(p: Plain) {
    p()
 // ^^^ K06007
}
