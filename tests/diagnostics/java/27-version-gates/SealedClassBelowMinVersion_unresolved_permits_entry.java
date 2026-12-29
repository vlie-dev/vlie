//! release: 16
//! tests: J27003 unresolved-permits-entry-ignored-below-17
//! verdict: javac 25.0.5 reject h=b2c96754473d6bb2 compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@4:1 compiler.err.expected@4:19
sealed class Shape permits Missing {}
//~^ J27003 unresolved-permits-entry-ignored-below-17
final class Square extends Shape {}
