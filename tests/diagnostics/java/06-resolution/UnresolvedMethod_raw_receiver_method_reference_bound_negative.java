//! expect: none
//! verdict: javac 25.0.5 accept h=bced838963def87d
import java.util.Optional;

class A {
    static class S<T extends String> {
        T p() { return null; }
    }

    void m(Optional<S> o) {
        o.map(S::p).map(s -> s.length());
    }
}
