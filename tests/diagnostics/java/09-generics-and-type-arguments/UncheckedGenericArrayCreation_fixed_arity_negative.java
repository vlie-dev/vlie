//! tests: J09016 fixed-arity-invocation
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=f6189b8bc9156951
import java.util.List;

class Calls {
    @SuppressWarnings("unchecked")
    static <T> void take(T... ts) {}

    @SuppressWarnings("unchecked")
    static void lists(List<String>... ls) {}

    static void over(List<String> l) {}

    @SuppressWarnings("unchecked")
    static void over(List<String>... ls) {}

    void run(List<String> a, List<String>[] arr) {
        lists(arr);
        take(new Object[] {a});
        take(arr);
        over(a);
    }
}
