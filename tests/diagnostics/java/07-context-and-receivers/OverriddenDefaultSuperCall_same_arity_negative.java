//! tests: J07019 same-arity-overload-not-overridden
//! expect: none
//! verdict: javac 27.0.1.1 accept h=00a421ba8c7a63b1
interface Parent<T> {
    default void choose(T value) { }
    default void choose(boolean value) { }
}

interface Branch extends Parent<String> { }

interface Better extends Parent<String> {
    default void choose(String value) { }
}

class Example implements Branch, Better {
    void run() {
        Branch.super.choose(true);
    }
}
