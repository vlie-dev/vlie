//! verdict: kotlinc 2.4.20 reject h=3a2d7a2c6814f9d0 INITIALIZER_TYPE_MISMATCH@7:22
//! tests: K10003 null-argument-informs-type-parameter
fun <T> pick(first: T, second: T): T = first

fun mismatched(): Int {
    val picked = pick(null, 1)
    val text: String = picked
                    // ^^^^^^ K08001 null-and-int-resolve-to-int-or-null
    return 0
}
