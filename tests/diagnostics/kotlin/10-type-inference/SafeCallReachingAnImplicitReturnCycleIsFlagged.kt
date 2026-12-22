fun a() = b()
     // ^^^^^ K10001 mutual-recursion
fun b() = a()
     // ^^^^^ K10001 mutual-recursion
fun String.ext() = a()
                // ^^^ K10001 call-into-cycle
class V {
    fun m() = a()
           // ^^^ K10001 call-into-cycle
}
fun k(s: String?, v: V?) {
                      // ^ K10001 call-into-cycle
    s?.ext()
 // ^^^^^^^^ K10001 call-into-cycle
    v?.m()
 // ^^^^^^ K10001 call-into-cycle
}
