//! verdict: kotlinc 2.5.0 accept h=c36e1b6a39b12918
//! tests: K09010 name-in-constraint-matching
//! expect: none
fun <T> f() where T : Number = Unit
