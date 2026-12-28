val size: Int = 1

class T {
    fun size() {}

    fun f() = size.isEmpty()
//            ^^^^^^^ K06004
}
