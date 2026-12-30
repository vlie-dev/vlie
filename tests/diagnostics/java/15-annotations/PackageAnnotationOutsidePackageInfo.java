//! verdict: javac 27.0.1.1 reject h=1bfb7e98001aa764 compiler.err.pkg.annotations.sb.in.package-info.java@3:1
// ===== file: shapes/Square.java =====
@Deprecated
//~^ J15008 annotated-package-in-an-ordinary-file
package shapes;

class Square {}
