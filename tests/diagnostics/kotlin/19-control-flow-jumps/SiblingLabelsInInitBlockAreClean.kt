//! expect: none
class A {
    init {
        loop@ while (true) {
            break@loop
        }
        loop@ while (true) {
            break@loop
        }
    }
}
