//! verdict: kotlinc 2.5.0 reject h=05df10ec09212210 ILLEGAL_INLINE_PARAMETER_MODIFIER@2:13 ILLEGAL_INLINE_PARAMETER_MODIFIER@2:37 ILLEGAL_INLINE_PARAMETER_MODIFIER@10:17
val f = fun(noinline a: () -> Unit, crossinline b: () -> Unit) {
         // ^^^^^^^^ K02029 anonymous-function-params
                                 // ^^^^^^^^^^^ K02029 anonymous-function-params
    a()
    b()
}

inline fun outer(block: () -> Unit) {
    val g = fun(noinline c: () -> Unit) { c() }
             // ^^^^^^^^ K02029 anonymous-function-params
    block()
    g {}
}
