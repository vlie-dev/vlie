//! tests: J01081 null-default-before-release-21
//! release: 17
//! verdict: javac 27.0.1.1 reject h=f738eda312ff2b3d compiler.err.feature.not.supported.in.source(compiler.misc.feature.case.null,-)@4:54 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.pattern.switch,-)@4:60
class Switches { void f(String o) { switch(o) { case null, default: break; } } }
//~^ J27014 case-null-below-release-21
//~^^ J27006 below-release-21
