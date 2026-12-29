//! release: 16
//! tests: J27003 permits-clause-ignored-below-17
//! verdict: javac 25.0.5 reject h=b503f573869f939e compiler.err.feature.not.supported.in.source.plural(compiler.misc.feature.sealed.classes,-)@4:1 compiler.err.expected@4:19
sealed class Shape permits Circle {}
//~^ J27003 permits-clause-ignored-below-17
final class Circle extends Shape {}
final class Square extends Shape {}
