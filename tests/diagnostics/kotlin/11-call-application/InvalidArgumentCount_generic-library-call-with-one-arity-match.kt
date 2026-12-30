//! tests: K11002 generic-library-call-with-one-arity-match
//! verdict: kotlinc 2.4.20 reject h=0f682ccc0dc9e8b6 ARGUMENT_TYPE_MISMATCH@3:41 ARGUMENT_TYPE_MISMATCH@3:44 ARGUMENT_TYPE_MISMATCH@3:47
fun explicitMismatch() = listOf<String>(1, 2, 3) //~ K11003 explicit-library-type-argument-mismatch
fun explicitMatch() = listOf<String>("a", "b", "c")
