//! release: 20
//! verdict: javac 27.0.1.1 reject h=9d76280d5447d2a4 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@3:54
class T { int f(Object o) { return switch (o) { case String s -> 1; default -> 0; }; } }
//                                                   ^^^^^^^^ J27006 below-release-21
