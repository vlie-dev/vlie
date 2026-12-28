//! expect: none
//! tests: K05003 distinct-overloads
fun f(x: Int) {}
fun f(x: String) {}
fun f(x: Int, y: Int) {}
fun f(x: Int?) {}
fun f(x: List<Int>) {}
fun f(x: List<String>) {}
