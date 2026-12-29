//! tests: J08001 array-element-varargs
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a82fe2d9b2cacd6d
import java.util.List;

abstract class ListCheck<SELF extends ListCheck<SELF, E>, E> {
    @SafeVarargs
    final SELF containsExactly(E... values) {
        return null;
    }
}

class Captures {
    static <T> ListCheck<?, T> check(List<T> values) {
        return null;
    }

    void run(List<String[]> captured) {
        check(captured).containsExactly(new String[] {"a"});
    }
}
