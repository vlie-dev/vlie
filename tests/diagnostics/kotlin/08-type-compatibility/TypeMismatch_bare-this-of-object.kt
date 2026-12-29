//! verdict: kotlinc 2.4.20 reject h=6c40ecba83515cb3 INITIALIZER_TYPE_MISMATCH@8:27 INITIALIZER_TYPE_MISMATCH@10:27
// Inside an object expression, bare `this` is the object and `this@ext` the
// enclosing extension's receiver.
fun String.ext() {
    val o = object {
        val own: Int = 1
        fun z() {
            val a: String = this@ext.length
                         // ^^^^^^^^^^^^^^^ K08001 labeled-this-of-enclosing-extension
            val b: String = this.own
                         // ^^^^^^^^ K08001 bare-this-of-object
        }
    }
}
