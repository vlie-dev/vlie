//! tests: J15018 non-reifiable-varargs-element
//! expect: none
//! xlint: varargs
//! verdict: javac 25.0.5 accept h=a8423d66fa9c95aa
import java.util.List;
class Holder {
    @SafeVarargs
    static <T> void typed(T... xs) {}
    @SafeVarargs
    static void lists(List<String>... xs) {}
}
