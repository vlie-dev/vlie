//! language-version: 2.0
//! kotlin-compiler: 2.1.21
//! tests: K22006 compound-statement
//! verdict: kotlinc 2.1.21 reject h=506914d365d56f1a NO_ELSE_IN_WHEN@15:26 NO_ELSE_IN_WHEN@20:23 NO_ELSE_IN_WHEN@25:5
// This compiler reads the parts of an intersection and the bound of a captured
// type at every language version, and a type parameter's bounds from 2.1 on.
interface Other
sealed interface Source {
    object File : Source
    object Memory : Source
}
enum class Mode { READ, WRITE }

fun intersection(other: Other) {
    if (other is Source) when (other) { //~ K22006 compound-statement
        Source.File -> {}
    }
}
fun <T> tested(mode: T) {
    if (mode is Mode) when (mode) { //~ K22006 compound-statement
        Mode.READ -> {}
    }
}
fun captured(modes: java.util.concurrent.atomic.AtomicReference<out Mode>) {
    when (modes.get()) { //~ K22006 compound-statement
        Mode.READ -> {}
    }
}
fun <T : Mode> bounded(mode: T) {
    when (mode) {
        Mode.READ -> {}
    }
}
fun <T : Mode?> definite(mode: T & Any) {
    when (mode) {
        Mode.READ -> {}
    }
}
