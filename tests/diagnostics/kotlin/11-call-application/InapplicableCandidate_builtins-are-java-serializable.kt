//! tests: K11003 builtins-are-java-serializable
//! verdict: kotlinc 2.4.20 reject h=fa9acac556f622db ARGUMENT_TYPE_MISMATCH@20:18 ARGUMENT_TYPE_MISMATCH@21:18 ARGUMENT_TYPE_MISMATCH@22:18 ARGUMENT_TYPE_MISMATCH@23:15
// The JVM classes of these builtins implement `java.io.Serializable`.
enum class E { A }
fun serializable(x: java.io.Serializable) {}
fun cloneable(x: Cloneable) {}
fun accepted(e: Exception, n: Number) {
    serializable("")
    serializable(1)
    serializable('c')
    serializable(true)
    serializable(E.A)
    serializable(e)
    serializable(n)
    serializable(arrayOf(1))
    serializable(intArrayOf(1))
    cloneable(arrayOf(1))
}
fun rejected(l: List<Int>, any: Any) {
    serializable(l) //~ K11003
    serializable(any) //~ K11003
    serializable(1u) //~ K11003
    cloneable("") //~ K11003
}
