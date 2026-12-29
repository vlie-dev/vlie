//! verdict: kotlinc 2.4.20 reject h=3983c6904d8d7aa7 UNSAFE_CALL@5:13
// The path that skips a safe call's selector keeps `x` nullable after it.
fun after(x: String?): Int {
    x?.let { println(it) }
    return x.length
        // ^ K12004 after-safe-call
}
