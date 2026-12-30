//! verdict: kotlinc 2.5.0 reject h=831d986de00a47a3 INITIALIZER_TYPE_MISMATCH@14:32
// A member class of a Kotlin local class preserves type arguments on its
// supertype clause in its own header scope.
fun m() {
    class L {
        open inner class B<T> {
            fun get(): T = TODO()
        }

        inner class C : B<String>()

        fun use() {
            val ok: String = C().get()
            val bad: Int = C().get() //~ K08001 local-class-member-class-parameterized-supertype
        }
    }
}
