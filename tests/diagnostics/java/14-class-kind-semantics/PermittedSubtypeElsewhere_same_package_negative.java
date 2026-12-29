//! tests: J14027 permitted-subtype-in-the-same-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ff20f4759eab02d1
// ===== file: shapes/Shape.java =====
package shapes;

public sealed class Shape permits shapes.Circle, Square { }
// ===== file: shapes/Circle.java =====
package shapes;

public final class Circle extends Shape { }
// ===== file: shapes/Square.java =====
package shapes;

public final class Square extends Shape { }
