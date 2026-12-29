//! tests: J01103 method-without-result-type
//! verdict: javac 27.0.1.1 reject h=d48927795a24547d compiler.err.invalid.meth.decl.ret.type.req@4:5
class Tasks {
    run() {}
//  ^^^ J01103 method-without-result-type
}
