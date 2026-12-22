//! expect: none
fun take(s: String?) {}

fun g(r: Result<String>) = take(r.getOrNull())
