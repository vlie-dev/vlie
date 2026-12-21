//! verdict: javac 25.0.5 reject h=b9807b805b4284af compiler.err.incompatible.diff.ret.same.type@7:1
interface Source<T> {
    byte read(String key);
    char read(T key);
}

interface Names extends Source<String> { }
//~^ J13022 supertype-parameterized-into-equal-signatures
