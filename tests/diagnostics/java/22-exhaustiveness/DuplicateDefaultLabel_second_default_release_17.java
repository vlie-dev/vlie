//! tests: J22005 second-default
//! release: 17
//! verdict: javac 25.0.5 reject h=807652b529f04724 compiler.err.duplicate.default.label@6:5
class T { void f(int n) { switch (n) {
    default: break;
    default: break; //~ J22005 second-default
} } }
