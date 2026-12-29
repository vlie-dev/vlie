//! tests: J11005 inferred-type-arguments-matching-arity
//! expect: none
//! verdict: javac 27.0.1.1 accept h=db2abbbcfa1a1a1e
// A generic method and a generic constructor called with the count they
// declare infer their type arguments.
class Matching {
    <T> Matching(T value) {
    }

    static <T> T id(T a) {
        return a;
    }

    void use() {
        id("a");
        new Matching("a");
    }
}
