//! tests: J11008 type-variable-array-erases-to-object-array
//! expect: none
//! verdict: javac 27.0.1.1 accept h=55d49b7dda13f4f6
class Box<E> {
    void store(Object... values) {}

    void copy(E[] elements) {
        store(elements.clone());
    }
}
