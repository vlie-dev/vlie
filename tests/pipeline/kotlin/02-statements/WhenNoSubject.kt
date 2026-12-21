fun classify(x: Int, y: Int): String {
    return when {
        x > y -> "bigger"
        x < y -> "smaller"
        else -> "equal"
    }
}
