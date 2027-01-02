//! verdict: kotlinc 2.5.0 reject h=08313ecbb39d9fea CONFLICTING_OVERLOADS@5:10 CONFLICTING_OVERLOADS@7:10 CONFLICTING_OVERLOADS@17:5 CONFLICTING_OVERLOADS@19:5
//! tests: K05003 hidden-open-member
open class Base {
    @Deprecated("", level = DeprecationLevel.HIDDEN)
    open fun open() {}
          // ^^^^ K05003
    open fun open() {}
          // ^^^^ K05003

    @Deprecated("", level = DeprecationLevel.HIDDEN)
    fun closed() {}
    fun closed() {}
}

interface Face {
    @Deprecated("", level = DeprecationLevel.HIDDEN)
    fun member()
     // ^^^^^^ K05003
    fun member()
     // ^^^^^^ K05003
}
