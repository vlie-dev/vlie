//! tests: K12001 iterable-extrema-nullability
//! verdict: kotlinc 2.4.20 reject h=f43e054a4da61063 INITIALIZER_TYPE_MISMATCH@11:19 INITIALIZER_TYPE_MISMATCH@12:20
fun range(values: List<Long>): LongRange = values.min()..values.max()

fun nonNullExtrema(values: Iterable<Long>) {
    val low: Long = values.min()
    val high: Long = values.max()
}

fun nullableExtrema(values: Iterable<Long>) {
    val low: Long = values.minOrNull() //~ K12001
    val high: Long = values.maxOrNull() //~ K12001
}
