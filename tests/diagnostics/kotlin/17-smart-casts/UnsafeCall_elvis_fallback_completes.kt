//! verdict: kotlinc 2.4.20 reject h=df358aa1e01827d1 UNSAFE_CALL@5:13
// An elvis whose fallback completes proves nothing about its operand.
fun completes(x: String?): Int {
    x ?: println("missing")
    return x.length
        // ^ K12004 elvis-fallback-completes
}
