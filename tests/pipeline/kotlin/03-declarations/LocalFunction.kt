fun outer(n: Int): Int {
    fun double(x: Int) = x * 2
    fun triple(x: Int): Int {
        return x * 3
    }
    val a = double(n)
    val b = triple(n)
    return a + b
}
