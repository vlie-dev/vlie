//! verdict: kotlinc 2.5.0 accept h=5cb45976647a3905
//! tests: K10006 typed-destructuring-lambda-parameter
//! expect: none
fun typedDestructuring(pair: Pair<Int, String>): Int {
    val select = { (first, second): Pair<Int, String> -> first }
    return select(pair)
}
