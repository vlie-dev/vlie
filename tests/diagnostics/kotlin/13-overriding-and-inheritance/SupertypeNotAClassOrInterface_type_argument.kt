//! tests: K13015 type-argument
//! expect: none
class Version<T> : Comparable<T> {
    override fun compareTo(other: T): Int = 0
}
