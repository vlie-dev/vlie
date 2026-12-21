fun outer() {
    infix fun local(x: Int): Int = x
                // ^^^^^^^^ K18004
}
