//! tests: K06004 every-body-is-analyzed
//! verdict: kotlinc 2.5.0 reject h=a42545d6308a3c55 UNRESOLVED_REFERENCE@9:21 UNRESOLVED_REFERENCE@12:13 UNRESOLVED_REFERENCE@17:25 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@20:15 CANNOT_INFER_PARAMETER_TYPE@20:18 CANNOT_INFER_PARAMETER_TYPE@20:18 UNRESOLVED_REFERENCE@20:25 UNRESOLVED_REFERENCE@22:39 UNRESOLVED_REFERENCE@24:37 UNRESOLVED_REFERENCE@25:14 UNRESOLVED_REFERENCE@27:25 UNRESOLVED_REFERENCE@30:17 UNRESOLVED_REFERENCE@34:41 UNRESOLVED_REFERENCE@38:29 UNRESOLVED_REFERENCE@39:29 UNRESOLVED_REFERENCE@43:27 UNRESOLVED_REFERENCE@48:11 UNRESOLVED_REFERENCE@50:24 UNRESOLVED_REFERENCE@55:25 UNRESOLVED_REFERENCE@59:30 UNRESOLVED_REFERENCE@60:29 UNRESOLVED_REFERENCE@62:21 UNRESOLVED_REFERENCE@63:29 UNRESOLVED_REFERENCE@66:24 UNRESOLVED_REFERENCE@69:29 UNRESOLVED_REFERENCE@71:21
open class Base(val value: Int)

interface Named {
    val name: String
}

val topLevel: Int = missing //~ K06004

val computed: Int
    get() = missing //~ K06004

var stored: Int = 0
    get() = field
    set(value) {
        field = value + missing //~ K06004
    }

val delegated by lazy { missing } //~ K06004

fun defaults(a: Int = 1, b: Int = a + missing): Int = b //~ K06004

class Header(named: Named, n: Int = missing) : //~ K06004
    Base(n + absent), //~ K06004
    Named by named {
    val property: Int = missing //~ K06004

    init {
        println(missing) //~ K06004
    }

    constructor(a: String) : this(object : Named {
        override val name: String = a + missing //~ K06004
    })

    class Nested {
        val property: Int = missing //~ K06004
        fun member(): Int = missing //~ K06004
    }

    companion object {
        val shared: Int = missing //~ K06004
    }
}

enum class Entry(val code: Int) {
    FIRST(missing), //~ K06004
    SECOND(2) {
        val own: Int = missing //~ K06004
    }
}

object Single {
    val property: Int = missing //~ K06004
}

fun local() {
    class Local(val a: Int = missing) { //~ K06004
        val property: Int = missing //~ K06004
        val computed: Int
            get() = missing //~ K06004
        fun member(): Int = missing //~ K06004
    }

    fun inner(a: Int = missing): Int = a //~ K06004

    val literal = object {
        val property: Int = missing //~ K06004
        init {
            println(missing) //~ K06004
        }
    }
}
