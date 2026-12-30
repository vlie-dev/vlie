//! tests: K05003 recovery-after-conflict
//! verdict: kotlinc 2.4.20 reject h=49c31e98e2bb56fd CONFLICTING_OVERLOADS@9:5 CONFLICTING_OVERLOADS@10:5 CONFLICTING_OVERLOADS@17:5 CONFLICTING_OVERLOADS@18:5
class Overloads {
    fun <T> create() {}

    @JvmName("createPlain")
    fun create() {}

    fun <A, B> create() {} //~ K05003 same-type-parameters
    fun <C, D> create() {} //~ K05003 same-type-parameters
}

interface First
interface Second

class Bounds {
    fun <T> take(count: Int) where T : First {} //~ K05003 bounds-alone-differ
    fun <T> take(count: Int) where T : Second {} //~ K05003 bounds-alone-differ
}

class Replaced {
    val value = 1

    @Deprecated("", level = DeprecationLevel.HIDDEN)
    val value = ""

    fun load() {}

    @Deprecated("", level = DeprecationLevel.HIDDEN)
    fun load() {}
}
