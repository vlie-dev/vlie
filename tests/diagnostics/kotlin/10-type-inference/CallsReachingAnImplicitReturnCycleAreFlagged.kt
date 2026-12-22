fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun d() = a()
       // ^^^ K10001 call-into-cycle
fun g() = d()
       // ^^^ K10001 call-into-cycle
fun e(): Int = a()
            // ^^^ K10001 call-into-cycle
fun h() { a() }
       // ^^^ K10001 call-into-cycle
     // ^ K10001 call-into-cycle
