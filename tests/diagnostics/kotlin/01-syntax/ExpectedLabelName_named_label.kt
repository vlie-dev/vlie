//! expect: none
//! tests: K01019 named-label
fun f() {
    l@ while (true) { break@l }
    listOf(1).forEach { return@forEach }
}
