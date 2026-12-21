fun sign(x: Int): String = when {
    x < 0 -> "negative"
    x == 0 -> "zero"
    else -> "positive"
}

fun tryOrNull(f: () -> String): String? =
    try {
        f()
    } catch (e: Throwable) {
        when {
            else -> null
        }
    }
