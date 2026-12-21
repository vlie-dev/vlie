//! expect: none
sealed class S

class Branch(val x: Int) : S()

class C {
    val Branch: Int = 1

    fun f(s: S): Int = when (s) {
        Branch -> 1
        else -> 0
    }
}
