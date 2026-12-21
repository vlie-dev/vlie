fun f(a: Int, vararg n: Int) {}
fun g(xs: IntArray?) = f(1, *xs)
                          // ^^ K11009
