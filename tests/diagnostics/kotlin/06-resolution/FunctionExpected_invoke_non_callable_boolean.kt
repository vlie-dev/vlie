//! verdict: kotlinc 2.4.20 reject h=7d968a72c79dd8a3 UNRESOLVED_REFERENCE@4:5
//! tests: K06007 invoke-non-callable-boolean
fun f(flag: Boolean) {
    flag()
 // ^^^^^^ K06007
}
