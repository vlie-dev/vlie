//! expect: none
fun f(s: String?) {
    if (s != null) {
        val ref = s::length
    }
}
