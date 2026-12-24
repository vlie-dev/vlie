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
