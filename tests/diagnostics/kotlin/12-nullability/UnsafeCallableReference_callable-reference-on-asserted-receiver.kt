//! verdict: kotlinc 2.5.0 accept h=d18afa126191d184
//! tests: K12011 callable-reference-on-asserted-receiver
//! expect: none
fun f(s: String?) = s!!::length
