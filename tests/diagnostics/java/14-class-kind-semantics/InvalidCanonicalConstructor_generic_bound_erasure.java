//! verdict: javac 27.0.1.1 reject h=a2409d978af1e8f3 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@3:22
record Bounded<T extends Number & Comparable<T>, U extends T>(U[] values) {
    Bounded(Number[] values) {
//~^ J14012 parameter-type-erases-to-component-type
        this.values = null;
    }
}
