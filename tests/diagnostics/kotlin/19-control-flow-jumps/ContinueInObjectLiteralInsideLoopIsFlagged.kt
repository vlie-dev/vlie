fun f() {
    while (true) {
        val o = object { init { continue } }
//                              ^^^^^^^^ K19002
    }
}
