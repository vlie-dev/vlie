//! tests: K46001 incompatible-target
//! verdict: kotlinc 2.5.0 reject h=6dede163cbbc035f INITIALIZER_TYPE_MISMATCH@3:31
fun f() { val x: Int = System.getProperty("user.name") } //~ K08001
