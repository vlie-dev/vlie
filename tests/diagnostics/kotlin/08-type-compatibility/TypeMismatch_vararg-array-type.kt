//! tests: K08001 vararg-array-type
//! verdict: kotlinc 2.4.20 reject h=fbd4fe8d96559434 INITIALIZER_TYPE_MISMATCH@9:20 INITIALIZER_TYPE_MISMATCH@11:23 INITIALIZER_TYPE_MISMATCH@13:23 INITIALIZER_TYPE_MISMATCH@17:18 INITIALIZER_TYPE_MISMATCH@22:20 INITIALIZER_TYPE_MISMATCH@23:23
// A `vararg` parameter is an array inside its function, and so is the
// property a constructor's `vararg val` declares.
class Names(vararg val names: String)
class Sizes(vararg val sizes: Int)

fun strings(vararg xs: String) {
    val first: Int = xs[0] //~ K08001
    for (x in xs) {
        val each: Int = x //~ K08001
    }
    val count: String = xs.size //~ K08001
}

fun ints(vararg xs: Int) {
    val all: Int = xs //~ K08001
    val same: IntArray = xs
}

fun properties(n: Names, s: Sizes) {
    val first: Int = n.names[0] //~ K08001
    val sizes: String = s.sizes //~ K08001
}
