//! expect: none
//! verdict: kotlinc 2.5.0 reject h=b624debc84a3d38e NO_COMPANION_OBJECT@9:7
// ===== file: p/Alias.kt =====
package p

typealias Callback = () -> Unit
// ===== file: main.kt =====
fun read() {
    p.Callback
}
