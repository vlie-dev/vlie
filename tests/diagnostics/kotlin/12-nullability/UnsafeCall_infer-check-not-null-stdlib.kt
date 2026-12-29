//! tests: K12004 infer-check-not-null-stdlib
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=14b68118e6b22f07
fun useCheckNotNull(x: String?): Int {
    checkNotNull(x)
    return x.length
}

fun useRequireNotNull(y: String?): Int {
    requireNotNull(y)
    return y.length
}
