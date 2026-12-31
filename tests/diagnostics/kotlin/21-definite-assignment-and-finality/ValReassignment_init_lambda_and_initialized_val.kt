//! verdict: kotlinc 2.5.0 reject h=2ab68724066be5f1 VAL_REASSIGNMENT@12:15 VAL_REASSIGNMENT@20:13 VAL_REASSIGNMENT@29:13 MUST_BE_INITIALIZED_OR_BE_ABSTRACT@35:5 VAL_REASSIGNMENT@37:15 VAL_REASSIGNMENT@46:7
class UninitDirect {
    val x: Int
    init {
        x = 2
    }
}

class InitInLambda {
    val y: Int = 1
    init {
        run { y = 2 } //~ K21002
    }
}

class Outer {
    val z: Int = 1
    inner class Inner {
        init {
            z = 2 //~ K21002
        }
    }
}

fun localClass() {
    class Local {
        val w: Int = 1
        fun m() {
            w = 2 //~ K21002
        }
    }
}

class UninitInLambda {
    val x: Int
    init {
        run { x = 2 }
    }
}

fun externalLocalWrite() {
    class L {
        val x: Int = 1
    }
    val l = L()
    l.x = 2 //~ K21002
}
