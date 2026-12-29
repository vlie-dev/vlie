//! verdict: kotlinc 2.4.20 accept h=a6983eb441a49e06
//! tests: K10003 generic-source-extension-receiver-informs
//! expect: none
class Box<T>(val v: T)
fun <T> Box<T>.twice(): Box<T> = Box(v)
fun <T> List<T>.mine(): List<T> = this
fun use(b: Box<Int>, x: List<Int>?) {
    val c = b.twice()
    val d = Box(1).twice()
    val e = x?.mine()
    val f = listOf(1).mine()
}
class K {
    fun run(b: Box<Int>) {
        val c = b.twice()
        val m = Box(1).mapped { it }
    }
    private fun <T> Box<T>.twice(): Box<T> = Box(v)
    private fun <T, R> Box<T>.mapped(f: (T) -> R): Box<R> = Box(f(v))
}
