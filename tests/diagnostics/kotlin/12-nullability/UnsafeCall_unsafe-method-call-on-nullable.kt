//! verdict: kotlinc 2.4.20 reject h=0c7fdf56132a04cd UNSAFE_CALL@7:26
//! tests: K12004 unsafe-method-call-on-nullable
class Box {
    fun open(): Int = 0
}

fun use(b: Box?): Int = b.open()
                     // ^ K12004
