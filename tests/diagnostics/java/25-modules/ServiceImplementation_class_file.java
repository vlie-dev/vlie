//! verdict: javac 27.0.1.1 reject h=3237de48494395bc compiler.err.service.implementation.not.in.right.module@23:5 compiler.err.service.implementation.not.in.right.module@25:5 compiler.err.service.implementation.doesnt.have.a.no.args.constructor@25:35 compiler.err.service.implementation.not.in.right.module@28:5 compiler.err.service.implementation.no.args.constructor.not.public@28:31 compiler.err.service.implementation.not.in.right.module@31:5 compiler.err.service.implementation.is.inner@31:48 compiler.err.service.implementation.not.in.right.module@34:5 compiler.err.service.implementation.provider.return.must.be.subtype.of.service.interface@34:51
// ===== file: modulepath/lib/module-info.java =====
module lib { exports lp; }
// ===== file: modulepath/lib/lp/Good.java =====
package lp; public class Good implements Runnable { public void run() {} }
// ===== file: modulepath/lib/lp/Args.java =====
package lp; public class Args implements AutoCloseable {
    public Args(int x) {}
    public void close() {}
}
// ===== file: modulepath/lib/lp/Own.java =====
package lp; public class Own implements Cloneable { private Own() {} }
// ===== file: modulepath/lib/lp/Outer.java =====
package lp; public class Outer {
    public class Inner implements java.io.Serializable {}
}
// ===== file: modulepath/lib/lp/Factory.java =====
package lp; public class Factory { public static Object provider() { return null; } }
// ===== file: m/module-info.java =====
// A class file is held to the rules a source class is.
module m {
    requires lib;
    provides Runnable with lp.Good;
    //~^ J25029 class-file-implementation
    provides AutoCloseable with lp.Args;
    //~^ J25029 class-file-implementation
    //~^^ J25030 class-file-constructors-all-take-parameters
    provides Cloneable with lp.Own;
    //~^ J25029 class-file-implementation
    //~^^ J25031 class-file-private-constructor
    provides java.io.Serializable with lp.Outer.Inner;
    //~^ J25029 class-file-implementation
    //~^^ J25032 class-file-inner-class
    provides java.util.concurrent.Callable with lp.Factory;
    //~^ J25029 class-file-implementation
    //~^^ J25039 class-file-provider-returns-unrelated-type
}
