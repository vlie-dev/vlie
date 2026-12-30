//! verdict: kotlinc 2.4.20 accept h=7dc173f8713a1d93
//! tests: K12004 smart-cast-and-chain
//! expect: none
fun f(x: Any?): Int {
    if (x is String && x.length > 0) {
        return x.length
    }
    return 0
}
