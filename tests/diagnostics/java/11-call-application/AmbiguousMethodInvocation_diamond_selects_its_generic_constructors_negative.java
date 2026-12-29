//! tests: J11006 diamond-selects-its-generic-constructors
//! expect: none
//! verdict: javac 27.0.1.1 accept h=60cf696c0b17ac17
// A diamond selects among its constructors read as generic methods over the
// class's type parameters (JLS 15.9.3), once: `Pair(String)` is more
// specific than `Pair(T)` there, though both read `Pair(String)` as members
// of the `Pair<String>` the diamond infers.
class Pair<T> {
    Pair(T value) {
    }

    Pair(String name) {
    }

    static Pair<String> make() {
        Pair<String> made = new Pair<>("x");
        return made;
    }
}
