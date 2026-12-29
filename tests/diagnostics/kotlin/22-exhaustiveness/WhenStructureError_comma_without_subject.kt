fun f(v: Int) = when {
    1, 2 -> "low"
 // ^^^^^^^^^^^^^ K22007 comma-without-subject
    else -> "other"
}
