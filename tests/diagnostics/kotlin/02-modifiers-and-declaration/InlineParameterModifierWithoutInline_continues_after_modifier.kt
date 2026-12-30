//! verdict: kotlinc 2.4.20 reject h=00c41ed7dc2a35b1 ILLEGAL_INLINE_PARAMETER_MODIFIER@2:11
fun runIt(noinline block: () -> Unit): Int {
       // ^^^^^^^^ K02029 continues-after-modifier
    block()
    return 1
}
