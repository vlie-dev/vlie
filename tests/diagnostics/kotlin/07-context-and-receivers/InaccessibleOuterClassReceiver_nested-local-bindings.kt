//! tests: K07004 nested-local-bindings
//! options: -Xcontext-parameters
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=8b03357cd3e1d215
class Outer(private val state: String, private val it: String = "") {
    fun ping(): Int = 0

    private class Nested {
        fun forLoop(xs: List<CharSequence>): Int {
            var total = 0
            for (state in xs) {
                total += state.length
            }
            return total
        }

        fun destructuredForLoop(pairs: List<Pair<CharSequence, Int>>): Int {
            var total = 0
            for ((state, n) in pairs) {
                total += state.length + n
            }
            return total
        }

        fun catchParam(): String? {
            return try {
                null
            } catch (state: Exception) {
                state.message
            }
        }

        fun whenSubject(x: Any): Int =
            when (val state = x.toString()) {
                else -> state.length
            }

        fun destructuringLocal(p: Pair<CharSequence, Int>): Int {
            val (state, n) = p
            return state.length + n
        }

        fun localFunction(): Int {
            fun ping(): Int = 1
            return ping()
        }

        fun destructuredLambda(pairs: List<Pair<CharSequence, Int>>): List<Int> =
            pairs.map { (state, n) -> state.length + n }

        fun implicitIt(xs: List<Int>): List<Int> = xs.map { it + 1 }

        context(state: CharSequence)
        fun contextParam(): Int = state.length

        context(ping: () -> Int)
        fun callableContextParam(): Int = ping()
    }
}
