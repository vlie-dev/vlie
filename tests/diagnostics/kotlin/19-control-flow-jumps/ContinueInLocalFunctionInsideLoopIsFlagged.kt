fun f() {
    while (true) {
        fun g() { continue }
//                ^^^^^^^^ K19002
    }
}
