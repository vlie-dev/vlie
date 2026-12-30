//! verdict: kotlinc 2.4.20 reject h=785d22e2fa0fb395 UNSUPPORTED@2:16
typealias F = (val x: Int, y: String) -> Unit
            // ^^^ K02004 continues-after-val-var
val ok: Int = 1
