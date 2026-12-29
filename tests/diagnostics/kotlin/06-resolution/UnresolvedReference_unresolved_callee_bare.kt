//! verdict: kotlinc 2.4.20 reject h=9a25df93454a1a3f UNRESOLVED_REFERENCE@4:5
//! tests: K06004 unresolved-callee-bare
fun f() {
    nonexistentFunction()
 // ^^^^^^^^^^^^^^^^^^^^^ K06004
}
