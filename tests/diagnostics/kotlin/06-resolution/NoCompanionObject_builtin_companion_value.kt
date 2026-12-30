//! verdict: kotlinc 2.4.20 accept h=7f028dded0808793
//! tests: K06009 builtin-companion-value
//! expect: none
fun f(): Any {
    val a = Int
    val b = String
    val c = Boolean
    return Pair(a, Pair(b, c))
}
