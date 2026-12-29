//! release: 21
//! verdict: javac 27.0.1.1 reject h=cbdc506e3fc574a5 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@8:1 compiler.err.types.incompatible(compiler.misc.incompatible.unrelated.defaults,-)@11:1 compiler.err.types.incompatible(compiler.misc.incompatible.abstract.default,-)@19:1
interface Measured<T> {
    default int length(T t) { return 1; }
    default int length(String s) { return 2; }
}

interface Use extends Measured<String> {}
//~^ J13010 defaults-of-one-interface-coincide

class Implementation implements Measured<String> {}
//~^ J13010 defaults-of-one-interface-coincide

interface Sized<T> {
    default int size(T t) { return 1; }
    int size(String s);
}

interface Half extends Sized<String> {}
//~^ J13026 default-and-abstract-of-one-interface-coincide
