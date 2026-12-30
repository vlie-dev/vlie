//! tests: J10002 unconstrained-variable-resolves-to-object
//! tests: J10002 upper-bounds-resolve-to-their-glb
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c51adf65497f033d
import java.io.Serializable;
import java.util.List;

class T {
    static <X> X make() { return null; }
    static <Y extends Number & Comparable<Y>> Y least(List<? extends Y> ys) { return null; }

    void f(List<Integer> is) {
        int h = make().hashCode();
        Integer i = least(is);
        Serializable s = make();
    }
}
