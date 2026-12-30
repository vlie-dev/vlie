//! tests: K10003 integer-literal-approximation-in-calls
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=cda4cd85babea3c9 RETURN_VALUE_NOT_USED@64:10
// Integer literal types approximate inside the solver: Int by default, a
// fitting upper bound such as Long or Byte when present, UInt/ULong for
// unsigned literals, and Int?/Long? when combined with null.
fun <T> id(x: T): T = x
fun <T : Comparable<T>> mx(a: T, b: T): T = a
fun <T> pick(a: T, b: T): T = a

fun takeInt(x: Int) {}
fun takeLong(x: Long) {}
fun takeUInt(x: UInt) {}
fun takeULong(x: ULong) {}

fun useLiterals() {
    val defaultInt = id(1)
    takeInt(defaultInt)

    val asLong: Long = id(1)
    takeLong(asLong)

    val asByte: Byte = id(1)
    val asShort: Short = id(1)
    val asNullableLong: Long? = id(1)
    val asNumber: Number = id(1)

    val defaultUInt = id(1u)
    takeUInt(defaultUInt)

    val asULong: ULong = id(1u)
    takeULong(asULong)

    val asUByte: UByte = id(1u)

    val maxDefault = mx(1, 2)
    takeInt(maxDefault)

    val maxLong: Long = mx(1, 2)
    takeLong(maxLong)

    val stdMaxDefault: Int = maxOf(1, 2)
    val stdMaxLong: Long = maxOf(1L, 2)
    val stdMaxUInt: UInt = maxOf(1u, 2u)

    val nestedLong: Long = id(id(1))
    takeLong(nestedLong)

    val nullableDefault: Int? = pick(1, null)
    val nullableLong: Long? = pick(1, null)

    val keep = listOf(
        asByte,
        asShort,
        asNullableLong,
        asNumber,
        asUByte,
        stdMaxDefault,
        stdMaxLong,
        stdMaxUInt,
        nullableDefault,
        nullableLong,
    )
    keep.size
}
