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
