//! verdict: kotlinc 2.4.20 reject h=58676aebdaa7092d RETURN_NOT_ALLOWED@4:12
class C {
    val x = run { 1 }
    init { return }
//         ^^^^^^ K19003 class-init
}
