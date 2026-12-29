//! verdict: kotlinc 2.4.20 reject h=816f9643f8f45f68 INACCESSIBLE_OUTER_CLASS_RECEIVER@17:26 INACCESSIBLE_OUTER_CLASS_RECEIVER@18:57 INACCESSIBLE_OUTER_CLASS_RECEIVER@19:31 INACCESSIBLE_OUTER_CLASS_RECEIVER@23:27
class Other {
    fun byReceiver() {}
}

fun byTopLevel() {}

class Outer {
    val byOwn = 1
    val byCompanion = 2
    val byReceiver = 3
    val byTopLevel = 4

    class Nested {
        fun byOwn() {}

        fun own(): Int = byOwn //~ K07004
        fun receiver(other: Other): Int = with(other) { byReceiver } //~ K07004
        fun topLevel(): Int = byTopLevel //~ K07004
    }

    class WithCompanion {
        fun read(): Int = byCompanion //~ K07004

        companion object {
            fun byCompanion() {}
        }
    }
}
