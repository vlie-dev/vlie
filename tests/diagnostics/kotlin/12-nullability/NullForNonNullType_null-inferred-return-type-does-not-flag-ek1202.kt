//! verdict: kotlinc 2.4.20 accept h=0de0df0739258288
//! tests: K12002 null-inferred-return-type-does-not-flag-ek1202
//! expect: none
// A `null` body has the type `Nothing?`, which is no implicit `Nothing`.
fun g() = null
