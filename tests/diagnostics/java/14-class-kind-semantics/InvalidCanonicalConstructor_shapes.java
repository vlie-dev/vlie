//! verdict: javac 27.0.1.1 reject h=e628cb9f6827e462 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@3:9 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@7:5 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@11:5 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.compact,-)@15:5
record Typed(int i) {
    <T> Typed(int i) { this.i = i; }
    //~^ J14032 type-parameters
}
record Delegating(int x) {
    Delegating(int x) { super(); this.x = x; }
    //~^ J14034 invokes-another-constructor
}
record Renamed(int x) {
    Renamed(int y) { this.x = y; }
    //~^ J14035 parameter-name-mismatch
}
record Returning() {
    Returning {
    //~^ J14036 compact-returns
        return;
    }
}
