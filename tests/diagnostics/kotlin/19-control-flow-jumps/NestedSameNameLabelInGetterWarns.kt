class A {
    val x: Int
        get() {
            loop@ while (true) {
                loop@ while (true) {
//              ^^^^ K19008
                    break@loop
                }
                break@loop
            }
            return 1
        }
}
