//! verdict: kotlinc 2.4.20 accept h=36ed6d9de30f96bf
//! tests: K06004 callable-reference-local-extension
//! expect: none
fun localReference(value: String) {
    fun String.local() = length
    with(value) { val reference = ::local }
}
