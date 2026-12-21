fun f(a: Int, b: Int) {}
fun g(xs: IntArray) = f(*xs, 1)
                     // ^^^ K11008
