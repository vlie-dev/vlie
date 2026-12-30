//! tests: K10003 nullable-argument-of-a-type-variable
//! verdict: kotlinc 2.4.20 reject h=093abd0a6b66b0fc INITIALIZER_TYPE_MISMATCH@9:16 INITIALIZER_TYPE_MISMATCH@10:16 INITIALIZER_TYPE_MISMATCH@11:16 INITIALIZER_TYPE_MISMATCH@12:16 INITIALIZER_TYPE_MISMATCH@13:16 INITIALIZER_TYPE_MISMATCH@14:16
fun <A> covariant(a: A?): List<A> = TODO()
fun <A> invariant(a: A?): MutableList<A> = TODO()
fun <A> direct(a: A?): A = TODO()
fun <A : Any> bounded(a: A?): MutableList<A> = TODO()
class Box<A>(a: A?)
fun <T> use(t: T, u: T?) {
    val a: Int = covariant(t) //~ K08001
    val b: Int = invariant(t) //~ K08001
    val c: Int = direct(t) //~ K08001
    val d: Int = bounded(t) //~ K08001
    val e: Int = invariant(t!!) //~ K08001
    val f: Int = Box(u) //~ K08001
}
