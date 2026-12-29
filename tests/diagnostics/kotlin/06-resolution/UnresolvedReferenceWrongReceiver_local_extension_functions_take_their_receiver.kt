//! verdict: kotlinc 2.4.20 accept h=8cd8f1780b5ac67c
//! tests: K06011 local-extension-functions-take-their-receiver
//! expect: none
// A local extension function answers a call on a value its receiver takes,
// before a property of the name and after a member that takes the arguments.
// It doesn't hide an extension of another type farther out.
class P(val size: Int) {
    fun own(): Int = 1
    fun take(i: Int): String = ""
    fun defaults(i: Int = 1, s: String = ""): String = ""
}
class Q
fun P.far(): String = ""
fun calls(p: P, q: Q, s: String, xs: List<Int>) {
    fun P.size(): Int = 1
    fun P.take(): Int = 1
    fun P.defaults(b: Boolean): Int = 1
    fun P.body(): Int = own()
    fun String.far(): Int = 1
    fun Q.over(): Int = 1
    fun P.over(): String = ""
    fun <T> T.any(): T = this
    fun List<Int>.size(): Int = this.size
    fun Int.twice(): Int = this * 2
    val a: Int = p.size()
    val b: Int = p.take()
    val c: String = p.take(1)
    val d: String = p.defaults(s = "")
    val e: Int = p.body()
    val f: String = p.far()
    val g: Int = s.far()
    val h: Int = q.over()
    val i: String = p.over()
    val j: String = s.any()
    val k: Int = xs.size()
    val l: Int = 1.twice()
}
fun conventions(p: P) {
    operator fun P.get(i: Int): Int = 1
    operator fun P.contains(i: Int): Boolean = true
    operator fun P.invoke(): Int = 1
    operator fun P.getValue(t: Any?, k: Any?): Int = 1
    val a: Int = p[0]
    val b: Boolean = 1 in p
    val c: Int = p()
    val d: Int by p
}
