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
