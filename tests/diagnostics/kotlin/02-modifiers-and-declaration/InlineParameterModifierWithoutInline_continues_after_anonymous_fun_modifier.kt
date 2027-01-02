//! verdict: kotlinc 2.5.0 reject h=f0808028ecd0f2cf ILLEGAL_INLINE_PARAMETER_MODIFIER@2:13 INITIALIZER_TYPE_MISMATCH@8:14
val f = fun(noinline a: () -> Unit): Int {
         // ^^^^^^^^ K02029 continues-after-anonymous-fun-modifier
    a()
    return 1
}

val bad: Int = "text" //~ K08001
