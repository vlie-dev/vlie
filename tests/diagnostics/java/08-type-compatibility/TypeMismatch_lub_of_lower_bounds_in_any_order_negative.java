//! tests: J08001 lub-of-lower-bounds-in-any-order
//! expect: none
//! verdict: javac 27.0.1.1 accept h=84d022fc641bf07e
import java.util.ArrayList;
import java.util.List;

class Picks {
    static <T> T pick3(T a, T b, T c) {
        return a;
    }

    void use() {
        List<Integer> li = new ArrayList<>(List.of(1));
        List<Long> ll = new ArrayList<>(List.of(2L));
        List<Number> ln = new ArrayList<>(List.of(3.0));
        var r1 = pick3(li, ll, ln);
        Number n1 = r1.get(0);
        var r2 = pick3(ln, li, ll);
        Number n2 = r2.get(0);
        var r3 = pick3(ll, ln, li);
        Number n3 = r3.get(0);
    }
}
