//! verdict: kotlinc 2.4.20 reject h=ad0b3fd2d56c94e8 INAPPLICABLE_CANDIDATE@32:32 INAPPLICABLE_CANDIDATE@34:32
//! tests: K10004 literals-beside-a-reference-take-its-parameter-type
// A literal beside a callable reference takes the reference's parameter type
// when it fits, as it does beside a function type.
fun ofInt(i: Int): String = ""
fun ofLong(i: Long): String = ""
fun ofLongWithDefault(i: Long, j: Int = 0): String = ""
fun ofByte(i: Byte): String = ""
fun ofAny(i: Any): String = ""
fun ofNumber(i: Number): String = ""
fun ofDouble(i: Double): String = ""
fun ofString(i: String): String = ""
fun <T, R> apply(x: T, f: (T) -> R): R = f(x)
fun <T> both(x: T, y: T, f: (T) -> String): T = x
fun fits(i: Int) {
    val a: String = apply(1, ::ofInt)
    val b: String = apply(1L, ::ofLong)
    val c: String = apply(-1, ::ofInt)
    val d: String = apply(1 + 2, ::ofInt)
    val e: String = apply(f = ::ofInt, x = 1)
    val f: String = apply(i, ::ofInt)
    val g: String = apply(1) { "" }
    val h: String = apply(1, ::ofLong)
    val j: String = apply(1, ::ofByte)
    val k: String = apply(1, ::ofAny)
    val l: String = apply(1, ::ofNumber)
    val m: String = apply(1.0, ::ofDouble)
    val n: Long = both(1, 2, ::ofLong)
    val o: String = apply(1, ::ofLongWithDefault)
}
fun mismatches() {
    val a: String = apply(1, ::ofDouble)
                 // ^^^^^^^^^^^^^^^^^^^^ K10004
    val b: String = apply(1, ::ofString)
                 // ^^^^^^^^^^^^^^^^^^^^ K10004
}
