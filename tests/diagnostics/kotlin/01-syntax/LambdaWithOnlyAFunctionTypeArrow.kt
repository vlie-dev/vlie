//! verdict: kotlinc 2.4.20 reject h=d641915a42245fa4 SYNTAX@3:27
// The only arrow is the function type's, so the lambda's own is missing.
val f = { a: (Int) -> Unit } //~ K01005
