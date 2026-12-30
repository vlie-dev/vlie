// ===== file: q/Library.kt =====
package q

fun top() {}
// ===== file: p/Holder.kt =====
package p

class Holder {
    fun member() {}

    /** [q.top] [Holder.member] [parameter] [missing] [label][q.top] [web](https://example.com) */
    fun documented(parameter: Int) {}
}
