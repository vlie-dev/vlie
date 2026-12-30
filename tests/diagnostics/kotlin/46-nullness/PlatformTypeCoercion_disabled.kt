//! tests: K46001 disabled
//! disable: K46001
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=f27d637fb6ad1eb2
fun f(): String = System.getProperty("user.name")
