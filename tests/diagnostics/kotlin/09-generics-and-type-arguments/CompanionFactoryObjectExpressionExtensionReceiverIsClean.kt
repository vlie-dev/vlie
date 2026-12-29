//! expect: none
interface Equality<T> {
    fun T.equal(other: T): Boolean
    companion object {
        fun <T> create(test: (T, T) -> Boolean): Equality<T> =
            object : Equality<T> {
                override fun T.equal(other: T): Boolean = test(this, other)
            }
    }
}
