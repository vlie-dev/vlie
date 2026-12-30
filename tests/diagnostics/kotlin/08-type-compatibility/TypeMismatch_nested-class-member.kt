//! verdict: kotlinc 2.4.20 reject h=672484d6bfeb074b INITIALIZER_TYPE_MISMATCH@4:30 INITIALIZER_TYPE_MISMATCH@8:30 INITIALIZER_TYPE_MISMATCH@12:30 INITIALIZER_TYPE_MISMATCH@16:30 INITIALIZER_TYPE_MISMATCH@20:47 INITIALIZER_TYPE_MISMATCH@23:43 INITIALIZER_TYPE_MISMATCH@26:39
class C {
    companion object {
        fun m() { val s: Int = "x" }
                            // ^^^ K08001 companion-object-member
    }
    class Nested {
        fun n() { val s: Int = "x" }
                            // ^^^ K08001 nested-class-member
    }
    inner class Inner {
        fun i() { val s: Int = "x" }
                            // ^^^ K08001 inner-class-member
    }
    object Named {
        fun o() { val s: Int = "x" }
                            // ^^^ K08001 nested-object-member
    }
    fun top() {
        val o = object { fun z() { val s: Int = "x" } }
                                             // ^^^ K08001 object-expression-in-function-member
    }
    val p = object { fun w() { val s: Int = "x" } }
                                         // ^^^ K08001 object-expression-in-property-member
}
val q = object { fun w() { val s: Int = "x" } }
                                     // ^^^ K08001 top-level-object-expression-member
