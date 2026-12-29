//! tests: K07004 local-statement-order
//! verdict: kotlinc 2.4.20 reject h=df8f3e76c89345d9 INACCESSIBLE_OUTER_CLASS_RECEIVER@8:26 INACCESSIBLE_OUTER_CLASS_RECEIVER@15:35 INACCESSIBLE_OUTER_CLASS_RECEIVER@21:25 INACCESSIBLE_OUTER_CLASS_RECEIVER@23:25 INACCESSIBLE_OUTER_CLASS_RECEIVER@29:26
class Outer(private val state: String) {
    fun ping(): Int = 0

    private class Nested {
        fun beforeDestructuring(p: Pair<String, Int>): Int {
            val result = state.length
                      // ^^^^^ K07004
            val (state, n) = p
            return result + state.length + n
        }

        fun duringDestructuringInitializer(): Int {
            val (state, n) = Pair(state, 1)
                               // ^^^^^ K07004
            return state.length + n
        }

        fun beforeAndDuringLocalProperty(): Int {
            val first = state.length
                     // ^^^^^ K07004
            val state = state.length
                     // ^^^^^ K07004
            return first + state
        }

        fun beforeLocalFunction(): Int {
            val before = ping()
                      // ^^^^ K07004
            fun ping(): Int = 1
            return before + ping()
        }
    }
}
