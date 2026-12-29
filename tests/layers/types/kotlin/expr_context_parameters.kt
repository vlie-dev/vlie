fun f() {
    val v = // Context anonymous function in expression position
fun testAnonymousFun(): String {
    val f = context(a: String) fun () = a
    return f("OK")
}

// Context local function declaration
context(a: String)
fun topLevel(): String = a

fun testLocalFun(): String {
    context(b: Int, c: String)
    fun local(): String = c + b
    return with(1) { local() }
}

// Context lambda (block body)
fun testContextLambda(): String {
    val f = context(a: String) { a }
    return "OK"
}
}
