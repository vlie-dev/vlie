//! tests: K46001 incompatible-target
//! verdict: kotlinc 2.4.20 reject h=6dede163cbbc035f INITIALIZER_TYPE_MISMATCH@3:22
fun f() { val x: Int = System.getProperty("user.name") } //~ K08001
