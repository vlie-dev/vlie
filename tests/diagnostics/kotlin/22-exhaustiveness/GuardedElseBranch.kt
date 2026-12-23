//! verdict: kotlinc 2.4.20 reject h=fb188168b10fc9d9 ELSE_MISPLACED_IN_WHEN@11:5
fun describe(value: Any, short: Boolean): String = when (value) {
    is String -> "text"
    else if short -> "other"
    is Int -> "number"
    else -> "a value of another type"
}

fun twoElse(value: Any): String = when (value) {
    is String -> "text"
    else -> "other" //~ K22003 else-before-another-entry
    else -> "again" //~ K22002 second-else
}
