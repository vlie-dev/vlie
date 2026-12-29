//! tests: J11009 not-a-member
//! expect: none
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=46459306ce7f77d1
import java.util.function.Consumer;
import java.util.function.Function;

class Parent {
    private void p(Consumer<String> c) {}
}

class Child extends Parent {
    void p(Function<String, Integer> f) {}

    public boolean equals(Function<String, Integer> f) {
        return false;
    }
}

interface WithStatic {
    static void s(Consumer<String> c) {}
}

class Implementor implements WithStatic {
    void s(Function<String, Integer> f) {}
}
