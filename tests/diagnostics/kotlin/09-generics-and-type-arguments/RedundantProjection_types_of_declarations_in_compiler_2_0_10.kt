//! language-version: 2.0
//! kotlin-compiler: 2.0.10
//! tests: K09018 declared-type
//! verdict: kotlinc 2.0.10 accept h=f1f6aa0740a2bcdd REDUNDANT_PROJECTION@8:30 REDUNDANT_PROJECTION@9:22 REDUNDANT_PROJECTION@10:25 REDUNDANT_PROJECTION@11:44 REDUNDANT_PROJECTION@12:37 REDUNDANT_PROJECTION@14:30 REDUNDANT_PROJECTION@17:23 REDUNDANT_PROJECTION@18:23 REDUNDANT_PROJECTION@20:23 REDUNDANT_PROJECTION@21:35
class Source<out T>
interface Producer<T>

fun parameter(source: Source<out Int>) {} //~ K09018 declared-type
fun result(): Source<out Int>? = null //~ K09018 declared-type
val nested: List<Source<out Int>> = emptyList() //~ K09018 declared-type
val implemented = object : Producer<Source<out Int>> {} //~ K09018 declared-type
val cast = object : Producer<Source<out Int>> {} as Any //~ K09018 declared-type
fun branch(value: Any?) = when (value) {
    object : Producer<Source<out Int>> {} -> 1 //~ K09018 declared-type
    else -> 0
}
val function: (Source<out Int>) -> Unit = {} //~ K09018 declared-type
val extension: Source<out Int>.() -> Unit = {} //~ K09018 declared-type
fun locals() {
    val local: Source<out Int>? = null //~ K09018 declared-type
    val lambda = { source: Source<out Int> -> source } //~ K09018 declared-type
}
