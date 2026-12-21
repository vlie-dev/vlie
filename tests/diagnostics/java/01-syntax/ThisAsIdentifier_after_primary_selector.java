//! tests: J01099 this-after-primary-selector
//! verdict: javac 25.0.5 reject h=32e42977dd6c7037 compiler.err.this.as.identifier@9:9
class Selectors {
    Selectors next() { return this; }
    void reset() {}

    void afterCall() {
        next().
        this.reset();
//      ^^^^ J01099 this-after-primary-selector
    }
}
