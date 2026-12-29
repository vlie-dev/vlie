//! tests: K10003 explicit-backing-field
//! verdict: kotlinc 2.4.20 reject h=162ade2e7e8121f8 UNRESOLVED_REFERENCE@28:19 UNRESOLVED_REFERENCE@30:34 INCONSISTENT_BACKING_FIELD_TYPE@32:5 UNRESOLVED_REFERENCE@33:17
val top: List<String>
    field = mutableListOf<String>()
fun useTop() { top.add("x") }
class Holder {
    val texts: List<String>
        field = mutableListOf<String>()
    val later: Any
        field: Int
    init { later = 1 }
    val runnable = Runnable { texts.add("y") }
    val literal = object : Runnable { override fun run() { texts.add("z") } }
    class Nested { fun use(h: Holder) { h.texts.add("x") } }
    companion object { fun use(h: Holder) { h.texts.add("x") } }
}
open class Generic<T : Any>(x: T) {
    val value: Any
        field: T = x
    fun use(o: Generic<String>): Int = o.value.length
}
fun local() {
    class Local {
        val texts: List<String>
            field = mutableListOf<String>()
        fun use() { texts.add("x") }
    }
    Local().texts.add("x") //~ K06004 outside-the-local-class
}
fun outside(h: Holder) { h.texts.add("x") } //~ K06004 outside-the-class
class Bad {
    val texts: List<String>
        field = absent() //~ K06004
}
