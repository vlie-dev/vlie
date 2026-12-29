//! expect: none
//! tests: K14024 member-function
@JvmInline value class Count(val value: Int) {
    fun next(): Int = value + 1
}
fun read(n: Count): Int = n.next()
