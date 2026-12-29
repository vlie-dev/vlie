//! verdict: kotlinc 2.4.20 accept h=2b7f005ffe36771e
//! tests: K08001 lambda-literal-integer-result
//! expect: none
// A lambda literal's numeric literal result takes the expected function
// type's result type where it fits, and the literal is `suspend` when that
// type is.
fun f() {
    val suspended: suspend () -> Int = { 1 }
    val long: () -> Long = { 1 }
    val written: (Int) -> Long = { x: Int -> 1 }
    val byte: () -> Byte = { 1 }
    val double: () -> Double = { 1.0 }
    val any: () -> Any = { 1 }
    val nullable: () -> Long? = { 1 }
    val own = { x: Int -> 0 }
    val ints: (Int) -> Int = own
}
