//! verdict: kotlinc 2.5.0 reject h=559451519f4b99af INVISIBLE_REFERENCE@8:18 INVISIBLE_REFERENCE@15:18 INVISIBLE_REFERENCE@16:19 INVISIBLE_REFERENCE@29:26 INVISIBLE_REFERENCE@30:26
open class Foo protected constructor()

fun ok(): Foo = object : Foo() {}

class Sub : Foo()

fun bad(): Foo = Foo() //~ K04002

class Outer {
    private class Secret
}

fun badNested() {
    val s: Outer.Secret? = null //~ K04004
    val a = Outer.Secret() //~ K04004
}

class HasCompanion {
    private companion object {
        val V = 1
        fun f() = 2
    }

    fun insideOk() = V + f()
}

fun outsideBad() {
    val x = HasCompanion.V //~ K04004
    val y = HasCompanion.f() //~ K04004
}
