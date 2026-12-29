//! verdict: javac 27.0.1.1 reject h=882f2fffaae65fae compiler.err.cant.apply.symbols(-,kindname.method)@19:21
// `this.<String>get(1)` fits neither `get`: the first by its bound, the
// second by its argument. The call is typed through the second, the one
// its type argument fits that takes the argument count, so it is a
// `String` and `.length()` reports nothing more, where typing it through
// the first, a `List<String>`, would report a missing method.
import java.util.List;

class Typed {
    <X extends Number> List<X> get(X x) {
        return null;
    }

    <X> X get(X x, int... rest) {
        return x;
    }

    void f() {
        int n = this.<String>get(1).length();
        //~^ J11002 typed-through-a-candidate-the-type-arguments-fit
    }
}
