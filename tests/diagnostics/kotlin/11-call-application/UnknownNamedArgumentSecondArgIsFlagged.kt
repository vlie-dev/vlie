fun f(a: Int, b: Int) {}
fun g() = f(1, c = 2)
                // ^ K11004
