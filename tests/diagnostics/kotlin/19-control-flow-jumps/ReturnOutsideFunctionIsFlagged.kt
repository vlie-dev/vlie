class C {
    val x = run { 1 }
    init { return }
//         ^^^^^^ K19003
}
