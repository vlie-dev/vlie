//! tests: K13004 type-parameter-bounds
//! verdict: kotlinc 2.4.20 reject h=9faaeaeb9da5b50c OVERRIDING_FINAL_MEMBER@15:5
abstract class Sink {
    open fun <S : Number> put(values: List<S>) {}

    @JvmName("putText")
    fun <S : CharSequence> put(values: List<S>) {}
}

class Numbers : Sink() {
    override fun <S : Number> put(values: List<S>) {}
}

class Texts : Sink() {
    override fun <S : CharSequence> put(values: List<S>) {}
    //                              ^^^ K13004 type-parameter-bounds
}
