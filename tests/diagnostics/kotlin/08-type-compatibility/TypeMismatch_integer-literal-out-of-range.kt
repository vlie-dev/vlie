//! tests: K08001 integer-literal-out-of-range
//! verdict: kotlinc 2.4.20 reject h=1f7a008292b82189 INITIALIZER_TYPE_MISMATCH@22:23 INITIALIZER_TYPE_MISMATCH@23:29 INITIALIZER_TYPE_MISMATCH@24:28 INITIALIZER_TYPE_MISMATCH@25:43 INITIALIZER_TYPE_MISMATCH@26:22 INITIALIZER_TYPE_MISMATCH@27:25 INITIALIZER_TYPE_MISMATCH@28:24 INITIALIZER_TYPE_MISMATCH@29:24 INITIALIZER_TYPE_MISMATCH@30:23 INITIALIZER_TYPE_MISMATCH@31:23 INITIALIZER_TYPE_MISMATCH@32:26 INITIALIZER_TYPE_MISMATCH@33:25 INITIALIZER_TYPE_MISMATCH@36:23 INITIALIZER_TYPE_MISMATCH@37:19 INITIALIZER_TYPE_MISMATCH@39:24
// An integer constant is each integer type that holds it, the result of an
// operator on constants an Int or a Long, and a variable without a type an Int.
fun constants(b: Boolean) {
    val long: Long = 1
    val byte: Byte = -128
    val nullable: Long? = 1
    val number: Number = 1
    val comparable: Comparable<Int> = 1
    val operator: Long = 1 + 2 * 3
    val shift: Long = 1 shl 2
    val called: Long = 1.plus(2)
    val branches: Long = if (b) 1 else 2
    val byteBranches: Byte = if (b) 1 else 2
    val joined = if (b) 1 else 2L
    val fromJoined: Long = joined
    val minimum = -2147483648
    val fromMinimum: Int = minimum
    val signed: Byte = +1

    val tooWide: Byte = -129 //~ K08001
    val tooWideShort: Short = 40000 //~ K08001
    val byteOperator: Byte = 1 + 1 //~ K08001
    val otherComparable: Comparable<Long> = 1 //~ K08001
    val text: String = 1 //~ K08001
    val character: Char = 65 //~ K08001
    val unsigned: UInt = 1 //~ K08001
    val double: Double = 1 //~ K08001
    val narrowed: Int = 1L //~ K08001
    val single: Float = 1.0 //~ K08001
    val byteBranch: Byte = if (b) 1 else 300 //~ K08001
    val byteEntry: Byte = when { b -> 1; else -> 300 } //~ K08001

    val int = 1
    val fromInt: Long = int //~ K08001
    val sum: Long = int + 1 //~ K08001
    val large = 3000000000
    val fromLarge: Int = large //~ K08001
}
