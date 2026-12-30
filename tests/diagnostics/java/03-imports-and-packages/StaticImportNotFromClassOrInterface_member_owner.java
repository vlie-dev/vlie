//! tests: J03006 single-static-import-from-a-member
//! verdict: javac 27.0.1.1 reject h=0861fc0c7cbaf934 compiler.err.static.imp.only.classes.and.interfaces@3:1 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@3:31
import static java.lang.System.out.println;
//~^ J03006 single-static-import-from-a-member
class Checks {
}
