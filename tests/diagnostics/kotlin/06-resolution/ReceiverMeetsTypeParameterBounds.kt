//! verdict: kotlinc 2.4.20 reject h=4ab7ee40ae3677c6 UNRESOLVED_REFERENCE_WRONG_RECEIVER@14:25
// An extension on its own type parameter takes the receivers that meet the
// parameter's bounds, an interface's and an object's type among them.
interface Shape
class Square : Shape
class Other
interface Named
object Single : Named

fun <T : Shape> T.outline(): T = this
fun <T> T.any(): T = this

fun square(s: Square): Square = s.outline()
fun other(o: Other) { o.outline() } //~ K06004
fun named(n: Named): Named = n.any()
fun single(): Single = Single.any()
fun library(n: Named?): Named? = n?.let { it.apply { } }
