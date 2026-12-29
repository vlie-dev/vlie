//! tests: J09014 after-failed-parse
//! tests: J09015 after-failed-parse
//! xlint: varargs, unchecked
//! verdict: javac 27.0.1.1 reject h=107b6632177575fc compiler.warn.varargs.unsafe.use.varargs.param@11:16 compiler.warn.unchecked.varargs.non.reifiable.type@14:32 compiler.err.illegal.start.of.expr@16:17
// javac checks varargs element types while it attributes, which it never
// does once the parse failed.
class Holder {
    Object[] kept;
    @SafeVarargs
    final <T> void store(T... xs) {
        kept = xs;
//~^ J09014
    }
    static <T> void typed(T... xs) {}
//~^ J09015
    int x = 1 + ;
//~^ J01008
}
