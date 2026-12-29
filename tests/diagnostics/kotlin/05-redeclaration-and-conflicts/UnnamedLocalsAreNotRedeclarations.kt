//! expect: none
//! options: -Xreturn-value-checker=full
//! tests: K05001 unnamed-local-properties
//! verdict: kotlinc 2.4.20 accept h=40563cad307080da
// Each local `val _` declares no name, so two of them don't conflict.
fun probe(it: Iterator<Int>) {
    val _ = it.next()
    val _ = it.next()
}
