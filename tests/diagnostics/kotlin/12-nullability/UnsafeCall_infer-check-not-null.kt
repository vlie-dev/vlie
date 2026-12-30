//! tests: K12004 infer-check-not-null
//! verdict: kotlinc 2.4.20 reject h=06b0bbcdf2d9dbbb UNSAFE_CALL@8:13 UNSAFE_CALL@13:13
fun checkNotNull(value: Any?): Any = value ?: error("null")
fun requireNotNull(value: Any?): Any = value ?: error("null")

fun useCheckNotNull(x: String?): Int {
    checkNotNull(x)
    return x.length //~ K12004
}

fun useRequireNotNull(y: String?): Int {
    requireNotNull(y)
    return y.length //~ K12004
}
