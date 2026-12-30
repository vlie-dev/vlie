//! tests: J08001 lub-merges-differing-type-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=012d43e2089c6ada
import java.io.Serializable;
import java.util.List;

class Lub {
    static <T> T pick(T a, T b) {
        return a;
    }

    static <T> T pick3(T a, T b, T c) {
        return a;
    }

    void use() {
        var x = pick(List.of("a"), List.of(1));
        Serializable s = x.get(0);
        Comparable<?> c = x.get(0);
        var y = pick3(List.of("a"), List.of(1), List.of(2.0));
        Serializable t = y.get(0);
    }
}
