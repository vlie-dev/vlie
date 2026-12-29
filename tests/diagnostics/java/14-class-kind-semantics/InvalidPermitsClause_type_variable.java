//! verdict: javac 27.0.1.1 reject h=94c50795f0959887 compiler.err.invalid.permits.clause(compiler.misc.is.a.type.variable,-)@3:33
class Outer<T> {
    sealed class Sealed permits T {}
    //~^ J14037 type-variable-entry
}
