//! verdict: kotlinc 2.4.20 reject h=4b3c0387ca516037 RETURN_NOT_ALLOWED@3:12
object O {
    init { return }
//         ^^^^^^ K19003 object-declaration
}
