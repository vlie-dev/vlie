//! tests: J09015 reported-at-first-parameter
//! xlint: unchecked
//! verdict: javac 25.0.5 accept h=f9098bd4145276a5 compiler.warn.unchecked.varargs.non.reifiable.type@10:19 compiler.warn.unchecked.varargs.non.reifiable.type@14:29
import java.util.List;

// javac reports at the first formal parameter, so a declaration that breaks
// its parameters over lines reports the line of the first; a receiver
// parameter is no formal parameter.
class Spread {
    Spread(String first,
    //~^ J09015 reported-at-first-parameter
            List<Integer>... rest) {}

    void m(Spread this, int count,
    //~^ J09015 reported-at-first-parameter
            List<String>... rest) {}
}
