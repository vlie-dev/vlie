//! verdict: kotlinc 2.4.20 accept h=1ea04c568bb82530 REDUNDANT_PROJECTION@15:31 REDUNDANT_PROJECTION@19:25
//! tests: K09018 kotlinc-name-on-declaration
class Consumer<in T>

@Suppress("REDUNDANT_PROJECTION")
fun suppressed(): Consumer<in String>? = null

@Suppress("redundant_projection")
fun lowercase(): Consumer<in String>? = null

@Suppress("Redundant_Projection")
fun mixedCase(): Consumer<in String>? = null

@Suppress("k09018")
fun lowercaseCode(): Consumer<in String>? = null
//~^ K09018 vlie-code-remains-case-sensitive

// noinspection REDUNDANT_PROJECTION
fun visible(): Consumer<in String>? = null
//                      ^^^^^^^^^ K09018 compiler-name-in-comment
