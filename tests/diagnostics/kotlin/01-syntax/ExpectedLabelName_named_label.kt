//! expect: none
//! tests: K01019 named-label
//! verdict: kotlinc 2.4.20 accept h=7ca257cc86eed623
fun f() {
    l@ while (true) { break@l }
    listOf(1).forEach { return@forEach }
}
