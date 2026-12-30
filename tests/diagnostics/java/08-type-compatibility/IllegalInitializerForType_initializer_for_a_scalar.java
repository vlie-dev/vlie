//! tests: J08013 initializer-for-a-scalar
//! tests: J08013 initializer-for-a-reference-type
//! tests: J08013 nested-initializer-for-a-component
//! verdict: javac 27.0.1.1 reject h=3c07e1642a876a41 compiler.err.illegal.initializer.for.type@6:16 compiler.err.illegal.initializer.for.type@10:24 compiler.err.illegal.initializer.for.type@12:23
class Grid {
    int size = { 1 };
//~^ J08013 initializer-for-a-scalar

    void build() {
        String label = { "a", "b" };
//~^ J08013 initializer-for-a-reference-type
        int[] row = { { 1 } };
//~^ J08013 nested-initializer-for-a-component
    }
}
