//! tests: K46001 binary-return
//! verdict: kotlinc 2.4.20 accept h=205d8d7783595ad4
fun f(): String = System.getProperty("user.name") //~ K46001 binary-return
