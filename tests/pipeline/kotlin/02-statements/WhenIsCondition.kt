fun classify(v: Any, range: IntRange): String {
    return when (v) {
        is String -> "string"
        !is Int -> "not int"
        in range -> "in range"
        !in range -> "not in range"
        else -> "other"
    }
}
