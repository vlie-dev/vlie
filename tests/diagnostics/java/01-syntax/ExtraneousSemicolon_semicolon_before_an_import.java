//! verdict: javac 27.0.1.1 reject h=ebc61648286fae46 compiler.err.extraneous.semicolon@4:1
// ===== file: shapes/Square.java =====
package shapes;
;
//~^ J01083 semicolon-before-an-import
import java.util.List;

class Square {
    List<String> names;
}
