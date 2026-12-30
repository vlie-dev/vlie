//! tests: K12001 iterable-extrema-nullability
//! verdict: kotlinc 2.5.0 reject h=f43e054a4da61063 INITIALIZER_TYPE_MISMATCH@11:28 INITIALIZER_TYPE_MISMATCH@12:29
fun range(values: List<Long>): LongRange = values.min()..values.max()

fun nonNullExtrema(values: Iterable<Long>) {
    val low: Long = values.min()
    val high: Long = values.max()
}

fun nullableExtrema(values: Iterable<Long>) {
    val low: Long = values.minOrNull() //~ K12001
    val high: Long = values.maxOrNull() //~ K12001
}
