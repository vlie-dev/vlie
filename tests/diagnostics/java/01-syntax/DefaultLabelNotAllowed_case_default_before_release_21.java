//! tests: J01081 case-default-before-release-21
//! release: 17
//! verdict: javac 27.0.1.1 reject h=54354343372c7167 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@5:10
class T { void f(int n) { switch (n) {
    case default: break; //~ J27006
    case default: break;
} } }
