//! verdict: kotlinc 2.4.20 reject h=b7c899922a83b38e UNRESOLVED_REFERENCE@4:5
//! tests: K06007 invoke-non-callable-string
fun f(s: String) {
    s()
 // ^^^ K06007
}
