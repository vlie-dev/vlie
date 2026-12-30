//! release: 15
//! verdict: javac 27.0.1.1 reject h=fbc67d9a8779f2e7 compiler.err.feature.not.supported.in.source(compiler.misc.feature.pattern.matching.instanceof,-)@3:54
class T { void f(Object o) { if (o instanceof String s) {} } }
//                                            ^^^^^^^^ J27004 below-release-16
