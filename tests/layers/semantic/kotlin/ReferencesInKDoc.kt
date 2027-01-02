// ===== file: q/Library.kt =====
package q

fun top() {}
fun top(value: Int) {}
fun top(value: String) {}
// ===== file: p/Holder.kt =====
package p

class Holder {
    fun member() {}
    fun member(value: Int) {}
    fun member(value: String) {}

    /** [q.top] [Holder.member] [parameter] [missing] [label][q.top] [web](https://example.com) */
    fun documented(parameter: Int) {}

    /** [q.top(Int)] [q.top(String)] [Holder#member(Int)] [Holder#member(String)] [Holder#member(Long)] */
    fun overloads() {}
}
