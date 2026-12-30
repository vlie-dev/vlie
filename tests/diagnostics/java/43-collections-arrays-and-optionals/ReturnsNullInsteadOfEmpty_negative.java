//! tests: J43002 nullable-or-nested-return
//! expect: none
//! enable: J43002
//! verdict: javac 27.0.1.1 accept h=7a2ef619d2713c9b
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.util.List;
import java.util.function.Supplier;

@Target({ElementType.METHOD, ElementType.TYPE_USE})
@interface Nullable {}

@interface CheckForNull {}

@interface NullableDecl {}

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

    @CheckForNull
    List<String> checked() {
        return null;
    }

    @NullableDecl
    List<String> declared() {
        return null;
    }

    // A type-use annotation on the return type says the same.
    String @Nullable [] array() {
        return null;
    }

    java.util.@Nullable List<String> qualified() {
        return null;
    }

    // An override of a library method answers to its contract.
    static class Library implements Supplier<List<String>> {
        @Override
        public List<String> get() {
            return null;
        }
    }

    abstract List<String> abstractMethod();
}
