//! tests: J20002 unresolved-constant-condition
//! verdict: javac 27.0.1.1 reject h=8f81af4591ce9e49 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@4:14
class UnresolvedCondition {
    { while (MISSING) { } }
    //       ^^^^^^^ J06004
}
