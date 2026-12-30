//! tests: J09014 safe-varargs-array-passed
//! xlint: varargs
//! verdict: javac 27.0.1.1 accept h=a9b35fb0555dfed6 compiler.warn.varargs.unsafe.use.varargs.param@20:20 compiler.warn.varargs.unsafe.use.varargs.param@22:19 compiler.warn.varargs.unsafe.use.varargs.param@24:17 compiler.warn.varargs.unsafe.use.varargs.param@26:34 compiler.warn.varargs.unsafe.use.varargs.param@28:38 compiler.warn.varargs.unsafe.use.varargs.param@30:29 compiler.warn.varargs.unsafe.use.varargs.param@32:23 compiler.warn.varargs.unsafe.use.varargs.param@34:38
import java.util.Arrays;
import java.util.Collection;
import java.util.Collections;
import java.util.List;

class Holder {
    static void sinkObject(Object o) {}
    static void sinkArray(Object[] o) {}
    static <X> void generic(X... xs) {}

    static class Target {
        Target(int n, Object[] o) {}
    }

    @SafeVarargs
    static <T> void pass(Collection<T> into, T... elems) {
        sinkObject(elems);
        //~^ J09014 safe-varargs-array-passed
        sinkArray(elems);
        //~^ J09014 safe-varargs-array-passed
        generic(elems);
        //~^ J09014 safe-varargs-array-passed
        Collections.addAll(into, elems);
        //~^ J09014 safe-varargs-array-passed
        List<T> list = Arrays.asList(elems);
        //~^ J09014 safe-varargs-array-passed
        String.format("%s", elems);
        //~^ J09014 safe-varargs-array-passed
        new Target(1, elems);
        //~^ J09014 safe-varargs-array-passed
        Runnable r = () -> sinkArray(elems);
        //~^ J09014 safe-varargs-array-passed
    }
}
