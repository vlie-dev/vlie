//! release: 13
//! verdict: javac 27.0.1.1 reject h=4e3c035a0ceb9a5a compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.switch.expressions,-)@3:33 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.switch.rules,-)@3:53
class T { int f(int x) { return switch (x) { case 1 -> 1; default -> 0; }; } }
//                              ^^^^^^ J27005 below-release-14
//                                                  ^^ J27014 switch-rule-below-release-14
