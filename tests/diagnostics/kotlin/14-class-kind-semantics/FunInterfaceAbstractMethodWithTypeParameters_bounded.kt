fun interface Comparer {
    fun <T : Comparable<T>> compare(a: T, b: T): Int
                         // ^^^^^^^ K14016 bounded
}
