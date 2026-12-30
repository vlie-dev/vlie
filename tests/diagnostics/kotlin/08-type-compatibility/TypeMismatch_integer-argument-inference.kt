//! tests: K08001 integer-argument-inference
//! verdict: kotlinc 2.4.20 reject h=1e83df27c38d2d5b ARGUMENT_TYPE_MISMATCH@36:15 ARGUMENT_TYPE_MISMATCH@37:15 INITIALIZER_TYPE_MISMATCH@38:22 INITIALIZER_TYPE_MISMATCH@39:29 INITIALIZER_TYPE_MISMATCH@40:20 INITIALIZER_TYPE_MISMATCH@41:27
// A constant meets a parameter as each integer type that holds it, and an
// Int parameter is preferred to one of another integer type.
fun takesLong(x: Long) {}
fun takesByte(x: Byte) {}
fun takesNumber(x: Number) {}
fun takesNullable(x: Long?) {}
fun <T> same(x: T): T = x
fun <T> first(a: T, b: T): T = a
fun <T : Comparable<T>> larger(a: T, b: T): T = a
fun preferred(x: Int): String = ""
fun preferred(x: Long): Int = 1
fun specific(x: Any): String = ""
fun specific(x: Long): Int = 1

fun calls() {
    takesLong(1)
    takesLong(1 + 1)
    takesLong(1 shl 2)
    takesByte(1)
    takesByte(-128)
    takesNumber(1)
    takesNullable(1)
    val long: Long = same(1)
    val byte: Byte = same(1)
    val longs: List<Long> = listOf(1, 2)
    val bytes: Set<Byte> = setOf(1, 2)
    val array: Array<Long> = arrayOf(1, 2)
    val mixed: Long = first(1, 2L)
    val bounded: Long = larger(1, 2)
    val int: Int = same(1)
    val chosen: String = preferred(1)
    val chosenLong: Int = specific(1)

    takesByte(300) //~ K11003
    takesByte(1 + 1) //~ K11003
    val text: String = same(1) //~ K08001
    val texts: List<String> = listOf(1, 2) //~ K08001
    val wrong: Int = preferred(1) //~ K08001
    val wrongLong: String = specific(1) //~ K08001
}
