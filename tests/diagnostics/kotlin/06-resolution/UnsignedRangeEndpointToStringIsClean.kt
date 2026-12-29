//! expect: none
// The member `toString` of an unsigned range's endpoint wins over the
// library's `toString` extensions, as it does for a signed range.
fun last(values: ULongRange): String = values.last.toString()

fun first(values: UIntRange): String = values.first.toString()

fun signed(values: IntRange): String = values.last.toString()
