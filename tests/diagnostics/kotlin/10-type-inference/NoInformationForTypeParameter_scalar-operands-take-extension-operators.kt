//! verdict: kotlinc 2.4.20 reject h=0d0d20aec80be611 INITIALIZER_TYPE_MISMATCH@30:16 INITIALIZER_TYPE_MISMATCH@32:19 INITIALIZER_TYPE_MISMATCH@34:16
//! tests: K10003 scalar-operands-take-extension-operators
// An operator a built-in class doesn't declare for its operand is the
// extension in scope, a literal's as well as a variable's.
class Vec(val x: Int)
operator fun Double.times(v: Vec): Vec = v
operator fun Int.plus(v: Vec): Vec = v
operator fun Int.times(v: Vec): Vec = v
operator fun Vec.plus(o: Vec): Vec = o
operator fun String.unaryPlus(): Vec = Vec(1)
operator fun String.minus(v: Vec): Vec = v
operator fun Int.contains(v: Vec): Boolean = true
operator fun Int.get(i: Int): Vec = Vec(i)
fun one(v: Vec) {}
fun scalars(v: Vec, n: Int, d: Double) {
    one(2.0 * v)
    one(1 + v)
    one(2 * v + v)
    val a = 2.0 * v + v
    one(a)
    val b: Int = (2.0 * v).x
    one(n + v)
    one(d * v)
    one(+"s")
    one("s" - v)
    one(3[4])
    val c: Boolean = v in 3
}
fun mismatches(v: Vec, d: Double) {
    val a: Int = 1 + v
              // ^^^^^ K08001 initializer-type
    val b: String = d * v
                 // ^^^^^ K08001 initializer-type
    val c: Int = +"s"
              // ^^^^ K08001 initializer-type
}
