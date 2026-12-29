//! verdict: kotlinc 2.4.20 accept h=731e4b0e81c3e2d2
//! expect: none
// A library value class that overrides `toString` declares one member.
fun unsigned(value: UInt): String = value.toString() + value.toString(16)

fun result(value: Result<Int>): String = value.toString()

fun hash(value: ULong): Int = value.hashCode()

fun equal(value: Result<Int>, other: Any?): Boolean = value.equals(other)

fun safe(value: ULong?): String? = value?.toString()
