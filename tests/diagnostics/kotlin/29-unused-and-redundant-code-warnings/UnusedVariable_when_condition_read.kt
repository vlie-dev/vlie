//! tests: K29001 when-condition-read
//! options: -Wextra
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=72c35d67d52723cb
fun byValue(n: Int): Int {
    val limit = 10
    val low = 1
    val high = 9
    return when (n) {
        limit -> 1
        low, high -> 2
        else -> 0
    }
}

fun byRange(n: Int): Int {
    val range = 1..5
    val excluded = 6..8
    return when (n) {
        in range -> 1
        !in excluded -> 2
        else -> 0
    }
}

fun byCondition(n: Int): Int {
    val limit = 3
    return when {
        n > limit -> 1
        else -> 0
    }
}

fun bySideEffect(n: Int): Int {
    var next = 0
    return when (n) {
        next++, next -> 1
        else -> 0
    }
}

fun byName(o: Any): Int {
    val s = "test"
    return when (o) {
        s -> 2
        else -> 0
    }
}
