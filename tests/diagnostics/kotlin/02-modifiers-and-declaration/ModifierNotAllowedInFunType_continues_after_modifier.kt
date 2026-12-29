//! verdict: kotlinc 2.4.20 reject h=25e50e521d2fa2b8 UNSUPPORTED@2:23
typealias Callback = (vararg x: Int, y: String) -> Unit
                   // ^^^^^^ K02003 continues-after-modifier
val ok: Int = 1
