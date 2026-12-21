//! expect: none
// Tests for suspend function type inference.
// Suspend functions produce TypeKind::Function { suspend: true }.

suspend fun fetchString(): String = "hello"
suspend fun fetchInt(): Int = 42

suspend fun combineResults(): String {
    val s = fetchString()
    val n = fetchInt()
    return s + n.toString()
}

// Higher-order suspend function.
suspend fun <T> retryable(block: suspend () -> T): T = block()

suspend fun useRetryable(): String {
    return retryable { fetchString() }
}
