//! tests: J11012 unresolved-first-parameter-cascade
//! verdict: javac 27.0.1.1 reject h=9cf50ea203e35477 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@9:14
import java.util.function.Function;

// `Missing` names no type, so the function type's first parameter isn't
// known and can't rule out the unbound search for `toString`: javac
// reports only where the name is written.
class Refs {
    Function<Missing, String> describe() {
//           ^^^^^^^ J06007
        return Object::toString;
    }
}
