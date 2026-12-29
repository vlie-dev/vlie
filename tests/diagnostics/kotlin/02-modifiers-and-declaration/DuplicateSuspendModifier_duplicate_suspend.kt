//! verdict: kotlinc 2.4.20 reject h=67e2a811baa5e507 REPEATED_MODIFIER@2:20
typealias Action = suspend suspend () -> Unit
                        // ^^^^^^^ K02001 duplicate-suspend
