//! tests: J11008 type-variable-array-erases-to-object-array
//! expect: none
//! verdict: javac 25.0.5 accept h=55d49b7dda13f4f6
class Box<E> {
    void store(Object... values) {}

    void copy(E[] elements) {
        store(elements.clone());
    }
}
