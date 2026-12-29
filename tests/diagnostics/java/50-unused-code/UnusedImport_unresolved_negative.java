//! tests: J50001 unresolved-import
//! verdict: javac 27.0.1.1 reject h=4672ebcdf3dae840 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@5:17
// An import that doesn't resolve reports J03001 alone: removing it as
// unused would hide the error.
import java.util.Nope;
//~^ J03001

class Checks {
    int count() {
        return 0;
    }
}
