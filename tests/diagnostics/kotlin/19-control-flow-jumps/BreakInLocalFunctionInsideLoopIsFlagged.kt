fun f() {
    while (true) {
        fun g() { break }
//                ^^^^^ K19001
        break
    }
}
