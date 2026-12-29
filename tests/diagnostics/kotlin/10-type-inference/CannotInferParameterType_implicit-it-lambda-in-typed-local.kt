//! verdict: kotlinc 2.4.20 accept h=cd8607d5d7475546
//! tests: K10006 implicit-it-lambda-in-typed-local
//! expect: none
// A lambda written without a parameter list takes the one parameter of the
// function type a local declares as `it`, whether its body reads it or not.
fun reads(): String { val h: (Int) -> String = { it.toString() }; return h(1) }
fun ignores(): String { val h: (Int) -> String = { "" }; return h(1) }
fun unit() { val h: (Int) -> Unit = { }; h(1) }
class Outer { class Nested { val h: (String) -> Int = { it.length } } }
