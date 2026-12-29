//! tests: J06005 type-variable-bounded-by-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=facd9e0f9c687dd5
// A type variable bounded by another has that variable's bounds' members
// (JLS 4.4, 4.9): a class's, a method's and an inner class's type variable
// bounded by `E extends CharSequence` each have `length()`.
class VarBound<E extends CharSequence, T extends E> {
    T held;

    int length() {
        return held.length();
    }

    <U extends E> int method(U u) {
        return u.length();
    }

    class Inner<V extends T> {
        V value;

        int inner() {
            return value.length();
        }
    }
}
