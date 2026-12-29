//! tests: K16004 annotation-group
annotation class First
annotation class Second

class Holder {
    @delegate:[First Second] val value: Int = 1
//~^ K16004
//~^^ K16004
}
