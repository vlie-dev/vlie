//! tests: K16002 fun-interface
interface Named
object Impl : Named

fun interface Runner : Named by Impl { //~ K16002
    fun run()
}
