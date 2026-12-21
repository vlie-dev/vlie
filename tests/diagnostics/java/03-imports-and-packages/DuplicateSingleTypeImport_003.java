//! verdict: javac 25.0.5 reject h=2a27ae962e8201e1 compiler.err.class.public.should.be.in.file(-,kindname.class)@4:8 compiler.err.class.public.should.be.in.file(-,kindname.class)@7:8 compiler.err.already.defined.single.import@10:1 compiler.err.ref.ambiguous@12:13
// ===== file: one.java =====
package one;
public class Handler {}
// ===== file: two.java =====
package two;
public class Handler {}
// ===== file: Run.java =====
import one.Handler;
import two.Handler;
//~^ J03003 two-source-types
class Run { Handler h; }
