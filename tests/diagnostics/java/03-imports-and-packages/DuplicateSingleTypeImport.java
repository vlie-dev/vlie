//! verdict: javac 27.0.1.1 reject h=14c160b839b1b788 compiler.err.class.public.should.be.in.file(-,kindname.class)@4:8 compiler.err.class.public.should.be.in.file(-,kindname.class)@7:8 compiler.err.already.defined.single.import@10:1
// ===== file: a.java =====
package a;
public class Widget {}
// ===== file: b.java =====
package b;
public class Widget {}
// ===== file: Main.java =====
import a.Widget; //~ J50001
import b.Widget; //~ J50001
//~^ J03003 two-source-types
class Main {}
