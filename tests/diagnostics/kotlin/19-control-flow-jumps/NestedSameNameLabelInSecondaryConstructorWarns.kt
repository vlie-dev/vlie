class A(x: Int) {
    constructor() : this(0) {
        loop@ while (true) {
            loop@ while (true) {
//          ^^^^ K19008
                break@loop
            }
            break@loop
        }
    }
}
