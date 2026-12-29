//! release: 16
//! verdict: javac 27.0.1.1 reject h=8897065146aad6a3 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@3:1 compiler.err.expected@3:19
sealed class Shape permits Circle {}
//~^ J27003 below-release-17
final class Circle extends Shape {}
