fun f(v: Int, flag: Boolean) = when (v) {
    1, 2 if flag -> "a"
 // ^^^^^^^^^^^^^^^^^^^ K22007 comma-with-guard
    else -> "b"
}
