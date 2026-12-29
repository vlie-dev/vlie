//! verdict: kotlinc 2.4.20 reject h=26d745a8bc590f84 ILLEGAL_INLINE_PARAMETER_MODIFIER@2:11
fun runIt(noinline block: () -> Unit) {
       // ^^^^^^^^ K02029 noinline-without-inline
    block()
}
