//! verdict: kotlinc 2.4.20 reject h=f7064121d9b398ba VAL_REASSIGNMENT@9:9 VAL_REASSIGNMENT@10:9 UNINITIALIZED_VARIABLE@12:17 UNINITIALIZED_VARIABLE@18:17 VAL_REASSIGNMENT@26:9 VAL_REASSIGNMENT@27:9 UNINITIALIZED_VARIABLE@29:17 VAL_REASSIGNMENT@43:9 VAL_REASSIGNMENT@44:9 UNINITIALIZED_VARIABLE@46:17 VAL_REASSIGNMENT@66:36 UNINITIALIZED_VARIABLE@68:46
// A local of a lambda, an anonymous function or a local function is checked
// as one of the body around it is.
fun call(f: (Int) -> Unit) = f(1)

fun outer(flag: Boolean) {
    fun next(p: Int) {
        val a = 1
        a = 2 //~ K21002 local-of-local-function
        p = 3 //~ K21002 parameter-of-local-function
        val b: Int
        println(b) //~ K21001 local-of-local-function
        val c: Int
        c = 1
        println(c)
        val d: Int
        if (flag) d = 1
        println(d) //~ K21001 local-of-local-function
        val e: Int
        if (flag) e = 1 else e = 2
        println(e)
    }
    next(1)
    call { x ->
        val a = 1
        a = 2 //~ K21002 local-of-lambda
        x = 3 //~ K21002 parameter-of-lambda
        val b: Int
        println(b) //~ K21001 local-of-lambda
        while (flag) {
            val inLoop: Int
            inLoop = 1
            println(inLoop)
        }
    }
    run {
        val c: Int
        run { c = 1 }
        println(c)
    }
    val anonymous = fun(q: Int) {
        val a = 1
        a = 2 //~ K21002 local-of-anonymous-function
        q = 1 //~ K21002 parameter-of-anonymous-function
        val b: Int
        println(b) //~ K21001 local-of-anonymous-function
    }
    anonymous(1)
    val captured: Int
    run { captured = 1 }
    println(captured)
    var written: Int
    while (flag) {
        call { written = 1; println(written) }
    }
}

class Host {
    val p: Int

    init {
        run { val q: Int; q = 1; println(q) }
        p = 1
    }

    val later by lazy { val z = 1; z = 2; z } //~ K21002 local-of-lambda

    fun member() = run { val z: Int; println(z) } //~ K21001 local-of-lambda
}
