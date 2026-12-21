//! verdict: javac 25.0.5 reject h=cf4361ac4e333748 compiler.err.does.not.override.abstract@6:1
interface Gen<T extends Number> {
    void accept(T value);
}

class Missing implements Gen<Integer> {
//~^ J13008 substituted-signature-unmet
    public void take(Integer value) {}
}
