//! tests: J11011 explicit-type-arguments-within-bounds
//! expect: none
//! verdict: javac 27.0.1.1 accept h=75155c601e15e265
class Measures {
    <X extends Number> void record() {
    }

    <X extends Number> X store(X value) {
        return value;
    }

    void use() {
        this.<Integer>record();
        Long l = this.<Long>store(1L);
    }
}
