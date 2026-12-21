class Consumer<in T>

fun suppressed() = @kotlin.Suppress("UNKNOWN", "REDUNDANT_PROJECTION") (null as Consumer<in String>?)

fun visible() = (null as Consumer<in String>?)
//~^ K09018 unannotated-expression
