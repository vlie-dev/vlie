fun f(a: Int, b: Int, c: Int) {}
fun g() = f(a = 1, b = 2, 3)
                       // ^ K11007
