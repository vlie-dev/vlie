//! verdict: kotlinc 2.4.20 reject h=9aaf4f690dbee0c1 INACCESSIBLE_OUTER_CLASS_RECEIVER@12:22 INACCESSIBLE_OUTER_CLASS_RECEIVER@21:19 INACCESSIBLE_OUTER_CLASS_RECEIVER@25:19 INACCESSIBLE_OUTER_CLASS_RECEIVER@29:29 INACCESSIBLE_OUTER_CLASS_RECEIVER@30:22 INACCESSIBLE_OUTER_CLASS_RECEIVER@31:21 INACCESSIBLE_OUTER_CLASS_RECEIVER@32:24 INACCESSIBLE_OUTER_CLASS_RECEIVER@34:13 INACCESSIBLE_OUTER_CLASS_RECEIVER@36:32 INACCESSIBLE_OUTER_CLASS_RECEIVER@37:45 INACCESSIBLE_OUTER_CLASS_RECEIVER@39:23
// An instance member of a class around a class that is not inner has no
// instance to be read from, whatever kind of class or body names it.
open class Base {
    val inherited = 1
}

interface Shape {
    val side: Int

    class Square {
        fun area() = side //~ K07004 outer-member-from-nested
    }
}

class Outer : Base() {
    var p = 1
    fun q() = 2

    object Single {
        fun f() = p //~ K07004 outer-member-from-nested
    }

    interface Face {
        fun f() = p //~ K07004 outer-member-from-nested
    }

    class Nested : Shape {
        override val side = p //~ K07004 outer-member-from-nested
        fun call() = q() //~ K07004 outer-member-from-nested
        fun own() = inherited //~ K07004 outer-member-from-nested
        fun text() = "$p" //~ K07004 outer-member-from-nested
        fun write() {
            p = 2 //~ K07004 outer-member-from-nested
        }
        fun parameter(x: Int = p) = x //~ K07004 outer-member-from-nested
        fun lambda() = listOf(1).map { it + p } //~ K07004 outer-member-from-nested
        inner class Deep {
            fun f() = p //~ K07004 outer-member-from-nested
        }
    }
}
