//! tests: K13004 type-parameter-bounds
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
