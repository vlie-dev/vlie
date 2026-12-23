//! verdict: kotlinc 2.4.20 reject h=a42545d6308a3c55 UNRESOLVED_REFERENCE@8:21 UNRESOLVED_REFERENCE@11:13 UNRESOLVED_REFERENCE@16:25 DELEGATE_SPECIAL_FUNCTION_NONE_APPLICABLE@19:15 CANNOT_INFER_PARAMETER_TYPE@19:18 UNRESOLVED_REFERENCE@19:25 UNRESOLVED_REFERENCE@21:39 UNRESOLVED_REFERENCE@23:37 UNRESOLVED_REFERENCE@24:14 UNRESOLVED_REFERENCE@26:25 UNRESOLVED_REFERENCE@29:17 UNRESOLVED_REFERENCE@33:41 UNRESOLVED_REFERENCE@37:29 UNRESOLVED_REFERENCE@38:29 UNRESOLVED_REFERENCE@42:27 UNRESOLVED_REFERENCE@47:11 UNRESOLVED_REFERENCE@49:24 UNRESOLVED_REFERENCE@54:25 UNRESOLVED_REFERENCE@58:30 UNRESOLVED_REFERENCE@59:29 UNRESOLVED_REFERENCE@61:21 UNRESOLVED_REFERENCE@62:29 UNRESOLVED_REFERENCE@65:24 UNRESOLVED_REFERENCE@68:29 UNRESOLVED_REFERENCE@70:21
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
