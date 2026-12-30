//! tests: J11011 non-generic-overload-ignores-type-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c7d7947292b1c008
// `store(Object)` isn't generic, so it ignores `<String>` and applies,
// while the generic `store`, whose bound `String` doesn't meet, drops out.
class Measures {
    <X extends Number> void store(X value) {
    }

    void store(Object value) {
    }

    void use() {
        this.<String>store("x");
    }
}
