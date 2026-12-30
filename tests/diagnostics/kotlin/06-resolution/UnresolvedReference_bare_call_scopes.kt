//! tests: K06004 bare-call-scopes
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=ce2ed67677257f6d RETURN_VALUE_NOT_USED_COERCION@33:33
// A bare call searches function literal receivers, locals, the extension
// receiver, the enclosing classes, then the package, and goes on past a scope
// with no applicable function.
fun Int.onInt() = 1
fun <T> T.any() = this
fun <T> List<T>.head(): T = this[0]
class C { fun only(x: Int) = 1 }
fun only(s: String) = "s"
fun pick(a: Int, f: (Int) -> Int) = 1
fun pick(a: Int, f: (Int, Int) -> Int) = "2"
fun local() {
    fun only(x: Int) = 1
    val s: String = only("x")
    val i: Int = only(1)
}
fun List<String>.head2(): String = head()
fun String.t(): Int = any().length
fun String.up(): String = uppercase() + run { this.length }
fun List<Int>.m(): Int = map { it + 1 }.first() + filter { it > 1 }.size
fun C.x(): String = only("x") + only(1)
fun use() {
    val a: Int = with("abc") { length + any().length }
    val b: String = with(C()) { only("x") }
    val c: Int = with(C()) { only(1) }
    val d: List<Int> = buildList { add(1); addAll(listOf(2)) }
    val e: Int = pick(1) { x -> x }
    val f: String = pick(1) { x, y -> x + y }
    val g: Int = "a".run { length }
    val h: Int = run { 1 }
    val i: String = "a".apply { length }
    val j: Int = listOf("a").run { head().length }
    val k = with("a") { uppercase().length + trim().length }
    repeat(3) { val z: Int = it }
}
fun named(a: Int, b: String) = 1
class D { fun named(b: Int, a: String) = "x"; fun z(): Int = named(a = 1, b = "x") }
class E { val only: Int = 1; fun z(): String = only("x") }
fun shadow() { val only = 1; val s: String = only("x") }
