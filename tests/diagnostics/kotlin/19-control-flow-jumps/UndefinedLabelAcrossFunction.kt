fun h() {
    fun inner() { target@ while (true) {} }
    while (true) { break@target }
                     // ^^^^^^^ K19004
}
