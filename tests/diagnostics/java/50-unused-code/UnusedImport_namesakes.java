//! tests: J50001 unresolved-import
//! verdict: javac 27.0.1.1 reject h=c1a26179591e5743 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:17 compiler.err.cant.resolve.location(compiler.misc.location,kindname.static)@7:1
import java.util.List;
//~^ J50001 single-type-import-unused
import java.lang.List;
//~^ J03001
import static java.lang.String.max;
//~^ J03001
import static java.lang.Math.max;
//~^ J50001 static-import-unused

class Example {}
