//! release: 16
//! tests: J27003 invalid-permits-clause-ignored-below-17
//! verdict: javac 25.0.5 reject h=2af7192fb6cf68d1 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@4:1 compiler.err.expected@4:19
sealed class Shape permits String, Shape {}
//~^ J27003 invalid-permits-clause-ignored-below-17
final class Square extends Shape {}
