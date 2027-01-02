//! release: 15
//! tests: J27014 qualified-or-annotated-string-constant-in-inner-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a9d197798359d1d5
// ===== file: TA.java =====
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
@interface TA {}

// ===== file: Outer.java =====
class Outer {
    class Inner {
        static final java.lang.String QUALIFIED = "q";
        static final @TA String ANNOTATED = "a";
    }
}
