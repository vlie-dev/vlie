//! tests: J01081 constant-default-before-release-21
//! release: 17
//! verdict: javac 25.0.5 reject h=84870d34acde97f8 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@4:48
class T { void f(int n) { switch (n) { case 1, default: break; } } } //~ J27006
