//! verdict: kotlinc 2.5.0 reject h=ce972319a3657e80 INTERFACE_AS_FUNCTION@5:13
interface Bar

fun make() {
    val x = Bar()
         // ^^^^^ K14035 interface
}
