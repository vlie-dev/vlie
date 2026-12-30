//! tests: J09016 reifiable-element
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=1de4090b89cceea6
import java.util.List;

class Calls {
    @SuppressWarnings("unchecked")
    static <T> void take(T... ts) {}

    static void wild(List<?>... ls) {}

    @SuppressWarnings("unchecked")
    static void anything(List<? extends Object>... ls) {}

    void run(List<String> a) {
        take("x", "y");
        take();
        wild(a, a);
        anything(a);
    }
}
