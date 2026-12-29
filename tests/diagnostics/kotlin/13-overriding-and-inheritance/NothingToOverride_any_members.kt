//! tests: K13003 any-members
//! expect: none
class Value(val n: Int) {
    override fun equals(other: Any?): Boolean = other is Value && other.n == n
    override fun hashCode(): Int = n
    override fun toString(): String = "Value($n)"
}
