//! tests: K02028 plain-anonymous-function-parameter
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=9f4ab03862f5ecf8
val f = fun(x: Int, y: String): Int {
    return x + y.length
}
