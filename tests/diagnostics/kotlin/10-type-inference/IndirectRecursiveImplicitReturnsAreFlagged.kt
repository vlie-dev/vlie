fun a() = b()
     // ^^^^^ K10001 indirect-recursion
fun b() = c()
     // ^^^^^ K10001 indirect-recursion
fun c() = a()
     // ^^^^^ K10001 indirect-recursion
