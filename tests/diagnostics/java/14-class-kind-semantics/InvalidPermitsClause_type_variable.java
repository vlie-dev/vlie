//! verdict: javac 25.0.5 reject h=6d3509daa0a5057a compiler.err.invalid.permits.clause(compiler.misc.is.a.type.variable,-)@3:33
class Outer<T> {
    sealed class Sealed permits T {}
    //~^ J14015 type-variable-entry
}
