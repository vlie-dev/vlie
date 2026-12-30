//! verdict: kotlinc 2.4.20 reject h=6524eb45f9a5fc09 REDECLARATION@4:18 REDECLARATION@5:18 CONFLICTING_OVERLOADS@7:1 CONFLICTING_OVERLOADS@8:1
//! tests: K05001 jdk-receiver-signature
//! tests: K05003 jdk-parameter-signature
val java.io.File.tag: Int get() = 1 //~ K05001
val java.io.File.tag: Int get() = 2 //~ K05001

fun take(value: java.time.Instant) {} //~ K05003
fun take(value: java.time.Instant) {} //~ K05003
