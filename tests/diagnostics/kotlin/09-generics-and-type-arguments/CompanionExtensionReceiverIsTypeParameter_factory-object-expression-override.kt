//! verdict: kotlinc 2.4.20 accept h=1accb5d30643b1ef
//! expect: none
//! tests: K09015 factory-object-expression-override
interface Equality<T> {
    fun T.equal(other: T): Boolean
    companion object {
        fun <T> create(test: (T, T) -> Boolean): Equality<T> =
            object : Equality<T> {
                override fun T.equal(other: T): Boolean = test(this, other)
            }
    }
}
