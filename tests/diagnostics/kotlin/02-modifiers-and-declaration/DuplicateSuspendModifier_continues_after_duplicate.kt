//! verdict: kotlinc 2.4.20 reject h=a9bcbf1192675736 REPEATED_MODIFIER@2:20
typealias Action = suspend suspend () -> Unit
                        // ^^^^^^^ K02001 continues-after-duplicate
val ok: Int = 1
