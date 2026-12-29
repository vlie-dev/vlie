//! release: 16
//! tests: J27003 unresolved-permits-entry-ignored-below-17
//! verdict: javac 27.0.1.1 reject h=53f137ad58920ed8 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@4:1 compiler.err.expected@4:19
sealed class Shape permits Missing {}
//~^ J27003 unresolved-permits-entry-ignored-below-17
//~^^ J01021
final class Square extends Shape {}
