//! verdict: javac 27.0.1.1 reject h=a96aa08089a6bce8 compiler.err.invalid.canonical.constructor.in.record(compiler.misc.canonical,-)@3:5
public record InvalidCanonicalConstructor_access(int x) {
    InvalidCanonicalConstructor_access {}
    //~^ J14031 less-access-than-record
}
