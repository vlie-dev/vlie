//! verdict: javac 25.0.5 reject h=cc361c5cbe902675 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@3:9 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@7:5 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@11:5 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.compact,-)@15:5
record Typed(int i) {
    <T> Typed(int i) { this.i = i; }
    //~^ J14012 type-parameters
}
record Delegating(int x) {
    Delegating(int x) { super(); this.x = x; }
    //~^ J14012 invokes-another-constructor
}
record Renamed(int x) {
    Renamed(int y) { this.x = y; }
    //~^ J14012 parameter-name-mismatch
}
record Returning() {
    Returning {
    //~^ J14012 compact-returns
        return;
    }
}
