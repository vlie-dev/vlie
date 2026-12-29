//! tests: K46001 safe-call-selector
//! tests: K46001 safe-receiver
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=3b0ab8cc5aefec99
fun length(): Int? = System.getProperty("user.name")?.length

fun trimmed(): String? = System.getProperty("user.name")?.trim()
fun chained(): Int? = System.getProperty("user.name")?.trim()?.length
