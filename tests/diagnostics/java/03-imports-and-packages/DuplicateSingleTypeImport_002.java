//! verdict: javac 25.0.5 reject h=c58d95da36e1421e compiler.err.class.public.should.be.in.file(-,kindname.class)@4:8 compiler.err.class.public.should.be.in.file(-,kindname.class)@7:8 compiler.err.already.defined.single.import@10:1
// ===== file: p.java =====
package p;
public class Service {}
// ===== file: q.java =====
package q;
public class Service {}
// ===== file: App.java =====
import p.Service; //~ J50001
import q.Service; //~ J50001
//~^ J03003 two-source-types
class App {}
