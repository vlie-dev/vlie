//! tests: J08001 cast-to-method-type-variable-shadowing-a-class-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=64dc0bc56ba46a7d
class Box<K> {
    static final Object EMPTY = new Object();

    @SuppressWarnings("unchecked")
    static <K> K empty() { return (K) EMPTY; }

    static <K> boolean holds(Object o) { return o instanceof Box<?>; }
}
