fun f(a: Int, b: Int) {}
fun g() = f(a = 1, a = 2)
                    // ^ K11005
