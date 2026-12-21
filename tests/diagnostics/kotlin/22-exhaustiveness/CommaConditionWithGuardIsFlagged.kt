fun f(v: Int, flag: Boolean) = when (v) {
    1, 2 if flag -> "a"
 // ^^^^^^^^^^^^^^^^^^^ K22007
    else -> "b"
}
