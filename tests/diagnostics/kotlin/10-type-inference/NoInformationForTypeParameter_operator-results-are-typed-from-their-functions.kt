//! verdict: kotlinc 2.4.20 reject h=8b251a4c769ee4b8 INITIALIZER_TYPE_MISMATCH@20:29 INITIALIZER_TYPE_MISMATCH@22:29 INITIALIZER_TYPE_MISMATCH@25:19 INITIALIZER_TYPE_MISMATCH@28:19 INITIALIZER_TYPE_MISMATCH@30:19 INITIALIZER_TYPE_MISMATCH@32:19 INITIALIZER_TYPE_MISMATCH@34:19 INITIALIZER_TYPE_MISMATCH@36:19 INITIALIZER_TYPE_MISMATCH@38:19 INITIALIZER_TYPE_MISMATCH@40:19 INITIALIZER_TYPE_MISMATCH@42:19
//! tests: K10003 operator-results-are-typed-from-their-functions
// An operator's result is its function's return type, an omitted one
// included, and not its operand's.
class W {
    operator fun plus(o: W) = o
    operator fun get(i: Int) = i
    operator fun minus(o: W) = 1
    operator fun times(o: W) = "x"
    operator fun unaryMinus() = 1
    operator fun unaryPlus(): Int = 1
    operator fun not() = 1
    operator fun invoke(i: Int) = i
    operator fun contains(i: Int) = true
}
class Box<T>(val value: T) {
    operator fun get(i: Int) = value
}
operator fun W.div(o: W) = 1
fun f(x: W) { val s: String = x + x }
                           // ^^^^^ K08001 initializer-type
fun g(x: W) { val s: String = x[0] }
                           // ^^^^ K08001 initializer-type
fun others(x: W, box: Box<Int>) {
    val a: String = x - x
                 // ^^^^^ K08001 initializer-type
    val b: String = x * x
    val c: String = x / x
                 // ^^^^^ K08001 initializer-type
    val d: String = -x
                 // ^^ K08001 initializer-type
    val e: String = +x
                 // ^^ K08001 initializer-type
    val h: String = !x
                 // ^^ K08001 initializer-type
    val i: String = x(1)
                 // ^^^^ K08001 initializer-type
    val j: String = 1 in x
                 // ^^^^^^ K08001 initializer-type
    val k: String = 1 !in x
                 // ^^^^^^^ K08001 initializer-type
    val l: String = box[0]
                 // ^^^^^^ K08001 initializer-type
    val m: Int = box[0]
}
