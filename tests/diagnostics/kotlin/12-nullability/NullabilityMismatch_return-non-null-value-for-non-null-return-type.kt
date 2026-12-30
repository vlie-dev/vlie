//! verdict: kotlinc 2.4.20 accept h=8404d8586174593f
//! tests: K12001 return-non-null-value-for-non-null-return-type
//! expect: none
fun f(): String {
    return "x"
}
