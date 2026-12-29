//! tests: K06004 java-members-of-mapped-types
//! verdict: kotlinc 2.4.20 reject h=c7f645bf819404e6 UNRESOLVED_REFERENCE@47:7 UNRESOLVED_REFERENCE@48:7 UNRESOLVED_REFERENCE@49:7 UNRESOLVED_REFERENCE@50:7
// A mapped type shows Kotlin some of its Java class's members.
fun maps(m: MutableMap<String, MutableList<Int>>, counts: MutableMap<String, Int>) {
    m.computeIfAbsent("a") { mutableListOf() }.add(1)
    counts.computeIfPresent("a") { k, v -> k.length + v }
    counts.compute("a") { _, v -> (v ?: 0) + 1 }
    counts.merge("a", 1) { x, y -> x + y }
    counts.putIfAbsent("a", 1)
    counts.replaceAll { k, v -> k.length + v }
    counts.replace("a", 1)
    with(counts) { computeIfAbsent("a") { it.length } }
}
fun MutableMap<String, Int>.extension() = computeIfAbsent("a") { it.length }
class Delegating(m: MutableMap<String, Int>) : MutableMap<String, Int> by m {
    fun fill() = computeIfAbsent("a") { it.length }
}
fun shapes(m: Map<String, Int>) {
    m.forEach { (k, v) -> println(k.length + v) }
    m.forEach { k, v -> println(k.length + v) }
}
fun collections(l: List<String>, ml: MutableList<String>, i: MutableIterator<String>) {
    l.stream().map { it.length } //~ K46001
    l.parallelStream()
    l.spliterator()
    l.forEach { println(it.length) }
    ml.removeIf { it.isEmpty() }
    ml.replaceAll { it + it.length }
    i.forEachRemaining { println(it.length) }
}
fun texts(s: String, c: CharSequence) {
    s.chars().filter { it > 3 } //~ K46001
    c.codePoints()
}
fun errors(t: Throwable) {
    t.initCause(t)
    t.fillInStackTrace()
    t.localizedMessage
    t.suppressed
    t.stackTrace
}
class Failure : Exception() {
    fun text() = localizedMessage
}
// A read-only type shows no member that writes, and the rest are hidden.
fun hidden(m: Map<String, Int>, l: List<String>, s: String) {
    m.computeIfAbsent("a") { 1 } //~ K06004
    l.removeIf { true } //~ K06004
    s.getBytes() //~ K06004
    s.charAt(1) //~ K06004
}
