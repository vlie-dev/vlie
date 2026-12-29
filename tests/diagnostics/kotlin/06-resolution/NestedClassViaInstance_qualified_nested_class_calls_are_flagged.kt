//! verdict: kotlinc 2.4.20 reject h=11755612175b5636 INITIALIZER_TYPE_MISMATCH@16:20 CREATING_AN_INSTANCE_OF_ABSTRACT_CLASS@21:5 INITIALIZER_TYPE_MISMATCH@26:23 INITIALIZER_TYPE_MISMATCH@31:20
//! tests: K06006 qualified-nested-class-calls-are-flagged
class Callable {
    class WithInvoke {
        companion object {
            operator fun invoke(): Int = 0
        }
    }

    abstract class Abstract

    class Plain(val x: Int)
}

fun constructorBeforeCompanionInvoke() {
    val wrong: Int = Callable.WithInvoke()
                  // ^^^^^^^^^^^^^^^^^^^^^ K08001 constructor-shadows-companion-invoke
}

fun abstractWithoutInvoke() {
    Callable.Abstract()
 // ^^^^^^^^^^^^^^^^^^^ K14031 qualified-abstract-construction
}

fun plain() {
    val wrong: String = Callable.Plain(1)
                     // ^^^^^^^^^^^^^^^^^ K08001 qualified-construction
}

fun packageQualified() {
    val wrong: Int = java.util.UUID(1L, 2L)
                  // ^^^^^^^^^^^^^^^^^^^^^^ K08001 package-qualified-construction
}
