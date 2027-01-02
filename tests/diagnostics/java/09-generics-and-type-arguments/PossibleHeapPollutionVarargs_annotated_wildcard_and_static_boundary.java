//! tests: J09015 annotated-wildcard-and-static-boundary
//! xlint: unchecked
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0a7c402eef16bc06
// ===== file: TA.java =====
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
@interface TA {}

// ===== file: Outer.java =====
import java.util.List;

class Outer<T> {
    void wildcard(List<@TA ?>... xs) {}

    static class Nested {
        static class T {}

        void take(T... xs) {}
    }
}
