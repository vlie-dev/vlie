//! tests: J09015 reifiable-or-annotated
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=ed0d38e862be95a5
import java.util.List;
class Holder {
    static void ints(int... xs) {}
    static void wild(List<?>... ls) {}
    @SafeVarargs
    static <T> void typed(T... xs) {}
}
