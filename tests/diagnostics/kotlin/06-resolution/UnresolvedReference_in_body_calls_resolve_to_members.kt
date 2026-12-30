//! verdict: kotlinc 2.4.20 accept h=22e5c9a027e34485
//! tests: K06004 in-body-calls-resolve-to-members
//! expect: none
// In-body calls `g(...)`, `a.b(...)` and `a?.b(...)` reach name resolution
// as method references, so declared members resolve and are typed with their
// return types.
class Box {
    fun g(): Int = 1
    fun b(): String = "b"
    fun run(a: Box, n: Box?): Int {
        val x: Int = g()
        val y: String = a.b()
        val z: String? = n?.b()
        return x
    }
}
