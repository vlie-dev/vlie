//! verdict: javac 25.0.5 reject h=4fea07f69bf6aee8 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@3:5
public record InvalidCanonicalConstructor_access(int x) {
    InvalidCanonicalConstructor_access {}
    //~^ J14012 less-access-than-record
}
