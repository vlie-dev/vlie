//! expect: none
//! tests: K01063 clause-on-next-line
fun f() {
    try { }
    catch (e: Exception) { }
    try { }
    finally { }
}
