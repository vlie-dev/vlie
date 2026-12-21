fun inCheck(x: Int, range: IntRange): Boolean {
    return x in range
}

fun notInCheck(x: Int, range: IntRange): Boolean {
    return x !in range
}

fun inWhen(x: Any): String {
    return when (x) {
        in listOf(1, 2, 3) -> "small"
        !in listOf(4, 5, 6) -> "other"
        else -> "medium"
    }
}
