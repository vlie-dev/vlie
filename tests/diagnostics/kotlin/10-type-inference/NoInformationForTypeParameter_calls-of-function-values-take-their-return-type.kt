//! verdict: kotlinc 2.5.0 reject h=59559ac320c57026 INITIALIZER_TYPE_MISMATCH@7:21 INITIALIZER_TYPE_MISMATCH@16:21 INITIALIZER_TYPE_MISMATCH@20:21 INITIALIZER_TYPE_MISMATCH@23:21 INITIALIZER_TYPE_MISMATCH@27:21 INITIALIZER_TYPE_MISMATCH@33:22
//! tests: K10003 calls-of-function-values-take-their-return-type
// A call of a local function or of a function-typed value has the function
// type's return type, and never the function type itself.
fun parameters(f: (Int) -> String, g: (Int) -> Int, n: Int.(Int) -> Int) {
    val a: String = f(1)
    val b: String = g(1)
                 // ^^^^ K08001 initializer-type
    val c: Int = n(1, 2)
}
fun locals() {
    fun declared(): Int = 1
    fun omitted() = "a"
    fun block(): String { return "a" }
    fun unit() { println(1) }
    val a: String = declared()
                 // ^^^^^^^^^^ K08001 initializer-type
    val b: String = omitted()
    val c: String = block()
    val d: String = unit()
                 // ^^^^^^ K08001 initializer-type
    val lambda = { x: Int -> x }
    val e: String = lambda(1)
                 // ^^^^^^^^^ K08001 initializer-type
    val expression = fun(x: Int): Int { return x }
    val f: Int = expression(1)
    val g: String = expression(1)
                 // ^^^^^^^^^^^^^ K08001 initializer-type
}
class Member(val f: (Int) -> String) {
    fun call() {
        val a: String = f(1)
        val b: Int = f(1)
                  // ^^^^ K08001 initializer-type
    }
}
