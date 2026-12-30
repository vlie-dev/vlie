//! verdict: kotlinc 2.4.20 reject h=bb2d768007f4782d UNRESOLVED_REFERENCE@4:5
//! tests: K06007 invoke-non-callable-int
fun f(n: Int) {
    n()
 // ^^^ K06007
}
