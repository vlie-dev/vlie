// A branch whose type is an error is reported and says nothing about the
// whole expression, whichever branch it is: the others give its type.
fun joins(n: Int, flag: Boolean, name: String?) {
    val first = if (flag) missing else 1
    val last = if (flag) 1 else missing
    val middle = when (n) {
        0 -> 1
        1 -> missing
        else -> 2
    }
    val chained = if (n == 0) 1 else if (n == 1) missing else 2
    val fallback = name ?: missing
    val operand = missing ?: 1
    val returned = run {
        if (flag) return@run 1
        missing
    }
    val none = if (flag) missing else other
    // kotlinc has a `Nothing?` for these two. The type stays unknown here, as
    // null doesn't tell what the other value is.
    val absent = if (flag) null else missing
    val untyped = if (flag) null else { s -> s }
    val leaves = if (flag) 1 else return
}

// Lambdas of several types have a common one that isn't computed, and none of
// them gives the expression its own.
fun lambdas(n: Int) {
    val entries = when (n) {
        0 -> { x: Int -> x }
        1 -> { x: Int -> "a" }
        else -> { x: Int -> 1L }
    }
    val chained =
        if (n == 0) {
            { x: Int -> x }
        } else if (n == 1) {
            { x: Int -> "a" }
        } else {
            { x: Int -> 1L }
        }
    val alike = when (n) {
        0 -> { x: Int -> x }
        1 -> missing
        else -> { x: Int -> x }
    }
}
