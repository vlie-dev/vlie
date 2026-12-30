//! verdict: kotlinc 2.4.20 accept h=2c56a92fc3334a00
//! tests: K06004 callable-reference-function-receiver
//! expect: none
fun reference(f: (Int) -> String) = f::invoke
