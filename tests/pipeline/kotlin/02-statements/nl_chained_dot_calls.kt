fun f() {
    fun f(x: List<Int>): String =
    x
    .filter { it > 0 }
    .map { it.toString() }
    .joinToString()
}
