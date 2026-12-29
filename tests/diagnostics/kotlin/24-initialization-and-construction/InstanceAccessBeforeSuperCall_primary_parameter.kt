//! tests: K24005 primary-parameter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1f7044984c19cb67
open class Base(input: Int) { val received: Int = input }

class D(val n: Int) : Base(n)
