//! verdict: kotlinc 2.4.20 accept h=0fa5aa3ef572947b
//! tests: K12011 callable-reference-after-null-check
//! expect: none
fun f(s: String?) {
    if (s != null) {
        val ref = s::length
    }
}
