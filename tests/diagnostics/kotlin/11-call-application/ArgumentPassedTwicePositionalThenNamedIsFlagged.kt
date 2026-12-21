fun f(a: Int, b: Int) {}
fun g() = f(1, a = 2)
                // ^ K11005
