//! tests: J32006 shadowed-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=932d37f9c098e024
import java.lang.ref.WeakReference;

// The member type `T` shadows the type variable, whose bound is value-based.
class Declares<T extends Integer> {
    static class T {}

    WeakReference<T> reference;
}
