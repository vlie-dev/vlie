//! expect: none
fun a(s: String?): Int {
    if (s != null) {
        return s.length
    }
    return 0
}
