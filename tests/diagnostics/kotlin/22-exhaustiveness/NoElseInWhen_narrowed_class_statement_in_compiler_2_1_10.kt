//! language-version: 2.1
//! kotlin-compiler: 2.1.10
//! tests: K22006 narrowed-class
//! verdict: kotlinc 2.1.10 reject h=35014cb30456e1a9 NO_ELSE_IN_WHEN@18:24 NO_ELSE_IN_WHEN@23:24 NO_ELSE_IN_WHEN@28:33 NO_ELSE_IN_WHEN@33:24 NO_ELSE_IN_WHEN@38:5
// A smart cast to a subtype gives the subject that one class.
sealed interface Source {
    object File : Source
    sealed interface Memory : Source {
        object Heap : Memory
        object Stack : Memory
    }
}

interface Marked
enum class Mode : Marked { READ, WRITE }

fun fromInterface(value: Marked) {
    if (value is Mode) when (value) { //~ K22006 narrowed-class
        Mode.READ -> {}
    }
}
fun fromAny(value: Any) {
    if (value is Mode) when (value) { //~ K22006 narrowed-class
        Mode.READ -> {}
    }
}
fun fromSealed(value: Source) {
    if (value is Source.Memory) when (value) { //~ K22006 narrowed-class
        Source.Memory.Heap -> {}
    }
}
fun fromNullable(value: Mode?) {
    if (value != null) when (value) { //~ K22006 narrowed-class
        Mode.READ -> {}
    }
}
fun platform(values: java.util.ArrayList<Mode>) {
    when (values.get(0)) { //~ K22006 narrowed-class
        Mode.READ -> {}
    }
}
