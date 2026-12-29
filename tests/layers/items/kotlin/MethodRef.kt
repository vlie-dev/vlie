fun isEven(x: Int): Boolean = x % 2 == 0

fun filter(xs: List<Int>): List<Int> {
    return xs.filter(::isEven)
}
