//! verdict: kotlinc 2.4.20 reject h=c0da8098409518ac SYNTAX@8:20 SYNTAX@10:23 SYNTAX@15:20
//! tests: K00004 next-line-is-a-new-statement
//! at: K00004@8:20
//! at: K00004@10:23
//! at: K00004@15:20
fun use(a: Any) = a
fun f(after: Int) {
    val text = "abc
    use(after)
    val more = "$after
    use(more)
    text
}
class C {
    val name = "abc
    fun g() = 1
}
