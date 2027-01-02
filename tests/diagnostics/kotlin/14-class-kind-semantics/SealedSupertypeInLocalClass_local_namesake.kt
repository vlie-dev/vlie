//! tests: K14029 namesake-declared-later
//! tests: K14029 local-namesake
//! verdict: kotlinc 2.5.0 reject h=67323c70c7df22e2 SEALED_SUPERTYPE_IN_LOCAL_CLASS@7:20 SEALED_SUPERTYPE_IN_LOCAL_CLASS@21:20
sealed class Shape

fun declaredLater() {
    class Circle : Shape()
                // ^^^^^ K14029 namesake-declared-later
    open class Shape
}

fun declaredBefore() {
    open class Shape
    class Circle : Shape()
}

fun inAnEndedBlock(flag: Boolean) {
    if (flag) {
        open class Shape
    }
    class Circle : Shape()
                // ^^^^^ K14029
}
