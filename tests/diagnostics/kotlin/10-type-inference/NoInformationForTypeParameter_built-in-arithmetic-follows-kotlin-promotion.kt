//! verdict: kotlinc 2.4.20 reject h=adbc15592ea752d7 INITIALIZER_TYPE_MISMATCH@25:17 INITIALIZER_TYPE_MISMATCH@27:18 INITIALIZER_TYPE_MISMATCH@29:18
//! tests: K10003 built-in-arithmetic-follows-kotlin-promotion
// The built-in operators: the wider operand decides, nothing is narrower
// than `Int`, and a `Char` minus a `Char` is an `Int`.
fun widens(i: Int, l: Long, b: Byte, s: Short, c: Char, f: Float, d: Double) {
    val a1: Long = i + 1L
    val a2: Long = l * i
    val a3: Int = b + b
    val a4: Int = -b
    val a5: Int = +s
    val a6: Int = c - 'a'
    val a7: Char = c + 1
    val a8: Double = i / d
    val a9: Float = l - f
}
fun unsigned(b: UByte, i: UInt, l: ULong) {
    val a1: UInt = b + b
    val a2: ULong = i + l
}
fun concatenates(s: String?) {
    val a1: String = s + "x"
    val a2: String = "x" + null
}
fun narrows(i: Int, l: Long, b: Byte, c: Char) {
    val a1: Int = i + l
               // ^^^^^ K08001 initializer-type
    val a2: Byte = b + b
                // ^^^^^ K08001 initializer-type
    val a3: Char = c - c
                // ^^^^^ K08001 initializer-type
}
