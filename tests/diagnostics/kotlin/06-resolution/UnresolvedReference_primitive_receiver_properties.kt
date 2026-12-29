//! tests: K06004 primitive-receiver-properties
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=18817e31dd72d13d
// A number is an object: a property is selected on it as on any other value,
// an extension property or one of its own.
import kotlin.math.sign

val Int.cube: Int get() = this * this * this
val Long.isHuge: Boolean get() = this > 1_000_000L

fun use(n: Long, c: Char): Int {
    val s: Int = n.sign
    val huge: Boolean = n.isHuge
    val literal: Int = 2.cube
    val code: Int = c.code
    return if (huge) s else literal + code + s.cube
}
