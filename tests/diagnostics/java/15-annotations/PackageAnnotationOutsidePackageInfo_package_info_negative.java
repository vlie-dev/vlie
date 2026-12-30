//! tests: J15008 annotation-in-package-info
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f612703e3163c636
// ===== file: shapes/package-info.java =====
@Deprecated
package shapes;
// ===== file: shapes/Square.java =====
package shapes;

class Square {}
