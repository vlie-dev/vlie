//! tests: J08001 thrown-value-on-the-next-line
//! varies: a preceding body grows while the throw statement stays unchanged
//! verdict: javac 27.0.1.1 reject h=e77ff35acf9c7f9d compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:9
// ===== file: Shifted.java =====
class Shifted {
    int first() {
        return 1;
    }

    void second() {
        throw
            1;
//~^ J08001
    }
}
// ===== after edit: Shifted.java =====
class Shifted {
    int first() {
        // A longer body moves the next declaration.
        return 1000;
    }

    void second() {
        throw
            1;
//~^ J08001
    }
}
