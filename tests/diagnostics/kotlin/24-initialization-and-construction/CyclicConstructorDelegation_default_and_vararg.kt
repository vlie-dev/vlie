//! tests: K24002 default-and-vararg
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=608b9f3e205148f8
class WithDefault(val n: Int = 0) { constructor(s: String) : this(s.length) }
class WithVararg(vararg val ns: Int) { constructor(s: String) : this(s.length) }
