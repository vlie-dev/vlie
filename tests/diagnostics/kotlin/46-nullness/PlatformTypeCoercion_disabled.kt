//! tests: K46001 disabled
//! disable: K46001
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f27d637fb6ad1eb2
fun f(): String = System.getProperty("user.name")
