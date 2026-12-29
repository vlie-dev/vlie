//! verdict: javac 27.0.1.1 reject h=57af3c83a01a348e compiler.err.class.in.unnamed.module.cant.extend.sealed.in.diff.package@9:42
// ===== file: circles/Circle.java =====
package circles;

public final class Circle extends shapes.Shape { }
// ===== file: shapes/Shape.java =====
package shapes;

public sealed class Shape permits circles.Circle { }
//~^ J14027 permitted-subtype-in-another-package
