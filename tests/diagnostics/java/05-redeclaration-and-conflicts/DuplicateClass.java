//! verdict: javac 27.0.1.1 reject h=f9dd2faad852de15 compiler.err.class.public.should.be.in.file(-,kindname.class)@4:8 compiler.err.duplicate.class@7:1
// ===== file: A.java =====
package p;
public class Widget {}
// ===== file: B.java =====
package p;
class Widget { int x; }
//~^ J05001 two-files-one-module
