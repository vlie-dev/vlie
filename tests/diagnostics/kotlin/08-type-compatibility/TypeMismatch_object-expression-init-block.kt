//! verdict: kotlinc 2.4.20 reject h=49e0c2815e194773 INITIALIZER_TYPE_MISMATCH@8:31 INITIALIZER_TYPE_MISMATCH@16:35 INITIALIZER_TYPE_MISMATCH@23:27 INITIALIZER_TYPE_MISMATCH@32:27
// An object expression's property initializers and `init` blocks are bodies
// of their own, so the object expressions they create are analyzed too.
fun local() {
    val outer = object {
        val property = object {
            fun member() {
                val text: Int = "property"
                             // ^^^^^^^^^^ K08001 object-in-an-object-property-initializer
            }
        }

        init {
            val created = object {
                fun member() {
                    val text: Int = "init"
                                 // ^^^^^^ K08001 object-in-an-object-init-block
                }
            }
        }

        init {
            val text: Int = "own"
                         // ^^^^^ K08001 object-expression-init-block
        }
    }
}

val topLevel = object {
    val inner = object {
        fun member() {
            val text: Int = "top"
                         // ^^^^^ K08001 object-in-a-top-level-object-property
        }
    }
}

fun captures(name: String) {
    val reader = object {
        val length: Int = name.length

        init {
            val copy: String = name
        }
    }
}
