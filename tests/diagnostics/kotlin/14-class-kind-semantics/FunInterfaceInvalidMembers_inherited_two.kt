interface A {
    fun a()
}

interface B {
    fun b()
}

fun interface TooMany : A, B
           // ^^^^^^^ K14007 inherited-two
