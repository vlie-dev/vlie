//! tests: J09010 annotated-constructor-reference
//! expect: none
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=16a27655b1015ffd
// A constructor reference's qualifier infers its type arguments as a diamond
// does (JLS 15.13.1), annotated or not, so `@CJ WeakReference::new` uses no
// raw type (checkstyle's `InputUnusedImportsFromStaticMethodRef`).
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;
import java.lang.ref.WeakReference;
import java.util.function.Function;

class AnnotatedReference {
    @Target(ElementType.TYPE_USE)
    @interface CJ {}

    static <T, R> Function<T, R> func(Function<T, R> f) {
        return f;
    }

    void annotated() {
        func(func(@CJ WeakReference::new));
        func(@CJ WeakReference::new);
        func(WeakReference::new);
    }
}
