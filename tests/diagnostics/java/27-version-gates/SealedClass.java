//! release: 16
//! verdict: javac 27.0.1.1 reject h=92e8dfa762da2e06 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@3:1 compiler.err.expected@3:19
sealed class Shape permits Circle {}
//~^ J27003 below-release-17
//                 ^ J01021
final class Circle extends Shape {}
