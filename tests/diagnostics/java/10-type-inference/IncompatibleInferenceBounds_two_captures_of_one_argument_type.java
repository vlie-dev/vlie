//! verdict: javac 27.0.1.1 reject h=750e1d9c02d662c8 compiler.err.cant.apply.symbol(compiler.misc.incompatible.eq.bounds,kindname.method)@8:9 compiler.err.cant.apply.symbol(compiler.misc.incompatible.eq.bounds,kindname.method)@13:9 compiler.err.cant.apply.symbol(compiler.misc.incompatible.eq.bounds,kindname.method)@18:9
import java.util.List;

class Captures {
    <T> void m(List<T> l1, List<T> l2) {}

    void lower(List<? super Captures> list) {
        m(list, list);
        //~^ J10002 two-captures-of-one-argument-type
    }

    void upper(List<? extends Captures> list) {
        m(list, list);
        //~^ J10002 two-captures-of-one-argument-type
    }

    void unbounded(List<?> first, List<?> second) {
        m(first, second);
        //~^ J10002 two-captures-of-one-argument-type
    }
}
