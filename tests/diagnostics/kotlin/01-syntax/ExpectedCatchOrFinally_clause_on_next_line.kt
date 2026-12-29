//! expect: none
//! tests: K01063 clause-on-next-line
//! verdict: kotlinc 2.4.20 accept h=850d2e2d2b238843
fun f() {
    try { }
    catch (e: Exception) { }
    try { }
    finally { }
}
