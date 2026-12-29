//! tests: K06009 companion-members-in-scope
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=4fd8329b6ce64748
open class Base {
    companion object {
        const val LIMIT = 10
        fun make(): Int = LIMIT
    }
}

class Outer : Base() {
    companion object {
        private const val STEP = 1
        fun next(from: Int): Int = from + STEP
    }

    val own: Int = STEP

    fun use(): Int = next(LIMIT) + make()

    class Nested {
        val inherited: Int = LIMIT
        fun use(): Int = next(STEP)
    }

    val literal = object {
        val step: Int = STEP
    }
}

val anonymous = object : Base() {
    val limit: Int = LIMIT
}
