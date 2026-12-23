class A {
    init {
        loop@ while (true) {
            loop@ while (true) {
//          ^^^^ K19008
                break@loop
            }
            break@loop
        }
    }
}
