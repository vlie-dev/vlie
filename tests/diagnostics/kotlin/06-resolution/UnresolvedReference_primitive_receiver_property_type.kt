//! tests: K06004 primitive-receiver-property-type
//! verdict: kotlinc 2.4.20 reject h=a1110845dfbf1030 INITIALIZER_TYPE_MISMATCH@8:19 INITIALIZER_TYPE_MISMATCH@10:19
// A property selected on a number has the type it declares.
val Int.cube: Int get() = this * this * this
val <T> T.boxed: List<T> get() = listOf(this)

fun use(n: Int) {
    val a: String = n.cube
                 // ^^^^^^ K08001
    val b: String = 2.cube
                 // ^^^^^^ K08001
    val c: List<Int> = n.boxed
}
