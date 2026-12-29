//! tests: K06007 invoke-non-callable-local-val
//! verdict: kotlinc 2.4.20 reject h=0762ea64b3bc49fd UNRESOLVED_REFERENCE@5:5
fun f() {
    val n = 42
    n() //~ K06007
}
