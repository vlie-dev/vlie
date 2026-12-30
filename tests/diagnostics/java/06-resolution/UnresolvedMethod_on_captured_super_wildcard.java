//! tests: J06005 method-missing-on-captured-super-wildcard
//! verdict: javac 27.0.1.1 reject h=6704a6c3f40b4fdf compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@9:24
import java.util.List;

class T {
    static <X> X first(List<X> l) { return l.get(0); }

    int f(List<? super Integer> l) {
        return first(l).intValue(); //~ J06005 method-missing-on-captured-super-wildcard
    }
}
