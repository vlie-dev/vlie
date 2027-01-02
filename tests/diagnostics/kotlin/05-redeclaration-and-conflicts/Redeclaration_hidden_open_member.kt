//! verdict: kotlinc 2.5.0 reject h=612d8f58e56c8a31 REDECLARATION@5:14 REDECLARATION@7:14
//! tests: K05001 hidden-open-member
open class Base {
    @Deprecated("", level = DeprecationLevel.HIDDEN)
    open val open = 1
          // ^^^^ K05001
    open val open = 2
          // ^^^^ K05001

    @Deprecated("", level = DeprecationLevel.HIDDEN)
    val closed = 1
    val closed = 2
}

class Final {
    @Deprecated("", level = DeprecationLevel.HIDDEN)
    val member = 1
    val member = 2
}
