//! tests: K14013 private-constructor
//! expect: none
sealed class S private constructor(val n: Int)
