//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a09b67af7f3f3b0a
object Registry {
    class Entry {
        fun go() {
            touch()
        }
    }
}

fun Registry.touch() {}

interface A {
    operator fun iterator(): Iterator<Int>
}

interface B {
    operator fun iterator(): Iterator<Int>
}

fun <T> iterateMultiBound(x: T) where T : A, T : B {
    for (i in x) {}
}

interface IterBase {
    fun iterator(): Iterator<Int>
}

interface IterSub : IterBase {
    operator override fun iterator(): Iterator<Int>
}

fun <T> iterSubAB(x: T) where T : IterBase, T : IterSub {
    for (i in x) {}
}

fun <T> iterSubBA(x: T) where T : IterSub, T : IterBase {
    for (i in x) {}
}

interface UnrelPlain {
    fun iterator(): Iterator<Int>
}

interface UnrelOp {
    operator fun iterator(): Iterator<Int>
}

fun <T> iterUnrelOpFirst(x: T) where T : UnrelOp, T : UnrelPlain {
    for (i in x) {}
}

class BothImpl : UnrelPlain, UnrelOp {
    override fun iterator(): Iterator<Int> = emptyList<Int>().iterator()
}

fun iterClassImpl(c: BothImpl) {
    for (i in c) {}
}
