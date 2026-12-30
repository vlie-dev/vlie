//! tests: K06011 extension-property-most-specific-receiver
//! verdict: kotlinc 2.4.20 reject h=47d36ff105f7725b INITIALIZER_TYPE_MISMATCH@15:23
interface Base
class Model : Base

class Sync {
    private val Any.p: String get() = ""
    private val Base.p: String get() = ""
    private val Model.p: Int get() = 0
    private val Model?.q: String get() = ""
    private val Model.q: Int get() = 0
    fun own(m: Model) {
        val a: Int = m.p
        val b: Int = m.q
        val c: String = m.p //~ K08001
    }
}

val Any.r: String get() = ""
val Model.r: Int get() = 0
val <T> T.s: String get() = ""
val Model.s: Int get() = 0

fun top(m: Model, n: Model?) {
    val a: Int = m.r
    val b: Int = m.s
    val c: String = n.s
}
