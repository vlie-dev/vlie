//! tests: K06008 overloads-of-integer-constants
//! verdict: kotlinc 2.4.20 reject h=adf80086709eaf60 OVERLOAD_RESOLUTION_AMBIGUITY@22:5
package overloads.constants

fun literals(x: Int, y: Long, xs: List<Int>) {
    val int: Int = maxOf(1, 2)
    val named: Int = maxOf(x, 2)
    val sized: Int = maxOf(1, xs.size)
    val many: Int = minOf(1, 2, 3, 4)
    val long: Long = maxOf(y, 2)
    val first: Long = maxOf(1L, 2)
}

fun narrow(value: Byte) = 1
fun narrow(value: Short) = ""

fun wide(value: Long) = 1
fun wide(value: Short) = ""

fun preferred() {
    val short: String = narrow(1)
    wide(1) //~ K06008
}

fun unsigned(value: UByte) = 1
fun unsigned(value: UShort) = ""

fun large(value: ULong) {}

fun unsignedConstants(flag: Boolean, small: UByte) {
    val first: String = unsigned(1u)
    val branches: String = unsigned(if (flag) 1u else 2u)
    val second: String = unsigned(300u)
    large(1u + 1u)
    large(1u and 2u)
    large(1u shl 2)
    val int: UInt = maxOf(1u, 2u)
    val long: ULong = maxOf(1uL, 2u)
    val byte: UByte = maxOf(small, 2u)
}
