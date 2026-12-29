//! release: 16
//! tests: J27003 invalid-permits-clause-ignored-below-17
//! verdict: javac 27.0.1.1 reject h=a1b251805f5d9583 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@4:1 compiler.err.expected@4:19
sealed class Shape permits String, Shape {}
//~^ J27003 invalid-permits-clause-ignored-below-17
//~^^ J01021
final class Square extends Shape {}
