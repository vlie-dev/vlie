//! tests: J08001 lub-is-an-intersection
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d5632ac719bd50ae
import java.io.Serializable;
import java.util.List;

class L {
    void f(boolean c) {
        var x = List.of(1, "a");
        Serializable s = x.get(0);
        Comparable<?> k = x.get(1);
        Serializable t = c ? 1 : "b";
    }
}
