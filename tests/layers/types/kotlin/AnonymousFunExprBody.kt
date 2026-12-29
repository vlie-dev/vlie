fun test() {
    val f1 = fun() = "hello"
    val f2 = fun(): String = "world"
    val f3 = fun(x: Int) = x + 1
    val f4: () -> Int = fun() = 42
}
