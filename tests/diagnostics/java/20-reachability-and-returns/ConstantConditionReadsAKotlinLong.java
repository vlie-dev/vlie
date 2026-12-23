//! expect: none
// ===== file: K.kt =====
const val YEAR_MS: Long = 365 * 24 * 3600 * 1000
const val WHOLE_YEAR_MS = 365L * 24 * 3600 * 1000
const val WRAPS = Int.MAX_VALUE + 1
// ===== file: Use.java =====
class Use {
    int computedInInt() { while (KKt.YEAR_MS == 1471228928L) {} }
    int computedInLong() { while (KKt.WHOLE_YEAR_MS == 31536000000L) {} }
    int wrapped() { while (KKt.WRAPS == Integer.MIN_VALUE) {} }
}
