//! tests: K04001 local-declarations-expose-nothing
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=4bf8bc4ae7c26790
// What a function declares in its body is visible there alone, so it exposes
// no type to anything.
private class Hidden { val n = 1 }
fun use(): Int {
    val local: Hidden = Hidden()
    fun inner(h: Hidden): Hidden = h
    class Local(val h: Hidden)
    return inner(local).n + Local(local).h.n
}
