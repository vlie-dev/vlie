//! tests: J43002 nullable-or-nested-return
//! expect: none
//! enable: J43002
//! verdict: javac 25.0.5 accept h=ddb33db900d1bd35
import java.util.List;
import java.util.function.Supplier;

@interface Nullable {}

abstract class ReturnsNullInsteadOfEmpty_negative {
    // The annotation says null is intended.
    @Nullable
    List<String> annotated() {
        return null;
    }

    // A String has no empty container to return.
    String text() {
        return null;
    }

    // The null belongs to the lambda and to the anonymous class.
    List<String> nested() {
        Supplier<List<String>> s = () -> null;
        Object o = new Supplier<String>() {
            public String get() {
                return null;
            }
        };
        return s.get();
    }

    // An override answers to the method it overrides.
    @Override
    public String toString() {
        return null;
    }

    abstract List<String> declared();
}
