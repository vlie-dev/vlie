//! tests: J10002 nested-call-resolved-eagerly
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c0a3ceb0e2fc3444
import java.util.ArrayList;
import java.util.List;

// `take(pick(a, b))`: `pick`'s `T` has the lower bounds `ArrayList<String>`
// and `ArrayList<Integer>`, two parameterizations of one generic class, so
// JLS 18.5.2.1 resolves it before `pick` meets `take`'s `List<U>`, and `U`
// takes the capture of their lub. `long x = pick(1, 2)` resolves `T` to
// `Integer` first, the wrapper among its bounds, which unboxes and widens to
// `long`.
class Eager {
    static <T> T pick(T a, T b) {
        return a;
    }

    static <U> int take(List<U> l) {
        return l.size();
    }

    long use(ArrayList<String> a, ArrayList<Integer> b) {
        int n = take(pick(a, b));
        long x = pick(1, 2);
        return n + x;
    }
}
