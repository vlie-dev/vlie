//! verdict: kotlinc 2.4.20 reject h=356989c7848f67df INACCESSIBLE_OUTER_CLASS_RECEIVER@14:21 INACCESSIBLE_OUTER_CLASS_RECEIVER@16:33 INACCESSIBLE_OUTER_CLASS_RECEIVER@21:36 INACCESSIBLE_OUTER_CLASS_RECEIVER@23:38 INACCESSIBLE_OUTER_CLASS_RECEIVER@44:28 INACCESSIBLE_OUTER_CLASS_RECEIVER@46:29
class Outer(private val state: String) {
    private class Common(state: CharSequence) {
        val length: Int by when (state.length) {
            0 -> state::length
            else -> state::length
        }
        val lazyLen: Int by lazy { state.length }
        val initial: Int = state.length
        init {
            val measured = state.length
        }
        val computed: Int
            get() = state.length
                 // ^^^^^ K07004
        fun fromMethod(): Int = state.length
                             // ^^^^^ K07004
        constructor(state: CharSequence, tag: Int) : this(state) {
            val secondary = state.length + tag
        }
        constructor(a: Int) : this(state)
                                // ^^^^^ K07004
        constructor(a: Int, b: Int = state.length) : this("")
                                  // ^^^^^ K07004
        var sink: Int
            get() = 0
            set(state) {
                val updated = state
            }
        val anon = fun(state: String): Int = state.length
    }

    private class WithDefault(state: CharSequence, val defaultLen: Int = state.length)

    private class WithProperty(val state: CharSequence) {
        fun fromMethod(): Int = state.length
    }

    private class WithBacktick(`state`: CharSequence) {
        val len: Int = `state`.length
    }

    private class WithoutParam {
        val length: Int by state::length
                        // ^^^^^ K07004
        val backtick: Int = `state`.length
                         // ^^^^^^^ K07004
    }
}
