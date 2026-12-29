//! tests: J10002 raw-in-nested-type-argument
//! verdict: javac 27.0.1.1 reject h=e7e70c1027cd757d compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@27:9 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@29:9 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@31:9 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@33:9 compiler.err.cant.apply.symbol(compiler.misc.infer.no.conforming.assignment.exists,kindname.method)@35:9
import java.util.ArrayList;
import java.util.List;

class Box<E> {}

@SuppressWarnings("rawtypes")
class RawSubList extends ArrayList {}

@SuppressWarnings("rawtypes")
class Calls {
    static <T> void boxInv(Box<List<T>> b) {}

    static <T> void boxCov(Box<? extends List<T>> b) {}

    static <T> void boxArr(Box<? extends List<T>[]> b) {}

    // Condition: raw types nested inside invariant or covariant type arguments
    // cannot satisfy parameterized bounds under JLS 18.2.3/18.2.4.
    void run(
        Box<List> rawBox,
        Box<? extends List> rawExtBox,
        Box<RawSubList> rawSubBox,
        Box<List[]> rawArrBox
    ) {
        boxInv(rawBox);
//      ^^^^^^^^^^^^^^ J10002 raw-in-nested-type-argument
        boxCov(rawBox);
//      ^^^^^^^^^^^^^^ J10002 raw-in-nested-type-argument
        boxCov(rawExtBox);
//      ^^^^^^^^^^^^^^^^^ J10002 raw-in-nested-type-argument
        boxCov(rawSubBox);
//      ^^^^^^^^^^^^^^^^^ J10002 raw-in-nested-type-argument
        boxArr(rawArrBox);
//      ^^^^^^^^^^^^^^^^^ J10002 raw-in-nested-type-argument
    }
}
