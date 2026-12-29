//! tests: K24002 ambiguous-arity
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=7ff85b0094fd51a8
class D(val n: Int) { constructor(s: String) : this(s.length) }
