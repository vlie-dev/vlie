//! tests: J09016 enum-constant-safe-varargs
//! xlint: unchecked
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e9c7d1ec41a36d26
import java.util.ArrayList;
import java.util.List;

enum Feature {
    ONE(new ArrayList<String>()),
    NONE,
    STRINGS(1, "a", "b");

    @SafeVarargs
    Feature(List<String>... lists) {
    }

    Feature(int rank, String... names) {
    }
}
