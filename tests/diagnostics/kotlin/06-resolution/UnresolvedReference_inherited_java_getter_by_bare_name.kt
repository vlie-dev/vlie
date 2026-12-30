//! tests: K06004 inherited-java-getter-by-bare-name
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=41e737ca804d2282 RETURN_VALUE_NOT_USED@16:5
// A bare name reads a Java getter of an implicit receiver as a property.
class Worker : Thread() {
    fun label() = name
    fun configure() {
        isDaemon = true
        if (isAlive) priority
    }
    inner class Inner { fun label() = name }
}
fun Thread.describe() = if (isAlive) name else null
fun use(t: Thread) {
    with(t) { isAlive }
    object : Thread() { fun label() = name }
}
