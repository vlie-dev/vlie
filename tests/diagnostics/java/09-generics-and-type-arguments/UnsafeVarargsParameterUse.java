//! tests: J09014 safe-varargs-array-stored
//! xlint: varargs
//! verdict: javac 27.0.1.1 accept h=bfccaaea0beff1d8 compiler.warn.varargs.unsafe.use.varargs.param@8:20 compiler.warn.varargs.unsafe.use.varargs.param@10:16 compiler.warn.varargs.unsafe.use.varargs.param@15:16
class Holder {
    Object[] kept;
    @SafeVarargs
    final <T> void store(T... xs) {
        Object q = xs;
        //~^ J09014 safe-varargs-array-stored
        kept = xs;
        //~^ J09014 safe-varargs-array-stored
    }
    @SafeVarargs
    static <T> T[] back(T... ys) {
        return ys;
        //~^ J09014 safe-varargs-array-stored
    }
}
