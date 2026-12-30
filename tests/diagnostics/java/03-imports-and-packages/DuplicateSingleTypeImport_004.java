//! verdict: javac 27.0.1.1 reject h=31317465413f6c57 compiler.err.already.defined.single.import@3:1
import java.util.List; //~ J50001
import java.awt.List; //~ J50001
//~^ J03003 two-jdk-types
class C {}
