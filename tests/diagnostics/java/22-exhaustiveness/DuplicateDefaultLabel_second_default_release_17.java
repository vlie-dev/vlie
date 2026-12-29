//! tests: J22005 second-default
//! release: 17
//! verdict: javac 27.0.1.1 reject h=807652b529f04724 compiler.err.duplicate.default.label@6:5
class T { void f(int n) { switch (n) {
    default: break;
    default: break; //~ J22005 second-default
} } }
