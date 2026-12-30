//! tests: K27006 soft-keyword-names-at-stable
//! language-version: 2.4
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e18009921567d3ae
// A soft keyword before a `:` is the name of the parameter, so each clause is
// one of an anonymous function and no call.
val anonymous = context(value: Int, out: Int) fun(): Int = value + out
val withParameter = context(open: Int) fun(x: Int): Int = x + open
context(data: Int) fun declared(): Int = data
fun context(first: Int, second: () -> Int): Int = first + second()
val call = context(1) { 2 }
