//! verdict: javac 27.0.1.1 reject h=29854dfa55f79bd6 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@3:13 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@6:14
record A(int... values) {
    A(int[] values) { this.values = values; } //~ J14012 parameter-type-erases-to-component-type
}
record B(int[] values) {
    B(int... values) { this.values = values; } //~ J14012 parameter-type-erases-to-component-type
}
