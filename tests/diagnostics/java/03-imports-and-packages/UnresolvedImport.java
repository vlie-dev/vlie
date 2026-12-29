//! verdict: javac 27.0.1.1 reject h=cf4adf96139223e6 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:17 compiler.err.doesnt.exist@4:14
import java.util.Nope;
//~^ J03001 missing-type-in-jdk-package
import nosuch.Thing;
//~^ J03001 missing-package
class C {}
