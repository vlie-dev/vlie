fun interface Transform {
    fun <T> apply(x: T): T
         // ^^^^^ K14016 unbounded
}
