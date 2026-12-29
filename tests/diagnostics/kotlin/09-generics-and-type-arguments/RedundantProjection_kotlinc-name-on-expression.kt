//! verdict: kotlinc 2.4.20 accept h=f561c73f50785ece REDUNDANT_PROJECTION@7:35
//! tests: K09018 kotlinc-name-on-expression
class Consumer<in T>

fun suppressed() = @kotlin.Suppress("UNKNOWN", "REDUNDANT_PROJECTION") (null as Consumer<in String>?)

fun visible() = (null as Consumer<in String>?)
//~^ K09018 unannotated-expression
