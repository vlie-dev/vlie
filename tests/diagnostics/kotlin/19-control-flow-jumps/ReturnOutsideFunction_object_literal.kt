//! verdict: kotlinc 2.4.20 reject h=f39404c5833f2489 RETURN_NOT_ALLOWED@3:12
val o = object {
    init { return }
//         ^^^^^^ K19003 object-literal
}
