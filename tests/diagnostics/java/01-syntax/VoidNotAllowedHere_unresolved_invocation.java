//! tests: J01072 unresolved-invocation
//! verdict: javac 25.0.5 reject h=318248ba3659241d compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@4:21
class Operands {
    int value = 1 + missing(); //~ J06005
}
