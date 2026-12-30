//! verdict: kotlinc 2.4.20 reject h=1377fbe9a476e7bb UNRESOLVED_REFERENCE@4:16
//! tests: K06010 unknown-package-prefix
//! tests: K06004 unresolved-dotted-receiver
fun f(): Int = nothere.length
            // ^^^^^^^ K06004
