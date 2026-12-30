//! tests: K18002 annotation-argument-is-no-modifier
//! tests: K18003 annotation-argument-is-no-modifier
//! tests: K18004 annotation-argument-is-no-modifier
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3d601d36a7a78083
const val operator = 1
const val infix = 2

annotation class Tag(val value: Int)

class Amount {
    @Tag(operator)
    fun compareTo(other: Amount): String = ""

    @Tag(infix)
    fun plus(a: Int, b: Int): Int = a + b
}
