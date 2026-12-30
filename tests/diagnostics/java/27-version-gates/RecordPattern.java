//! release: 20
//! verdict: javac 27.0.1.1 reject h=489399467fcf62f3 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.deconstruction.patterns,-)@3:48
class T { void f(Object o) { if (o instanceof R(int x)) {} } record R(int x) {} }
//                                            ^^^^^^^^ J27007 record-pattern-below-release-21
