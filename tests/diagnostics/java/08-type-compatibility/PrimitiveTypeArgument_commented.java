//! verdict: javac 27.0.1.1 reject h=c1e4870eeee1d01a compiler.err.type.found.req(compiler.misc.type.req.ref,-)@7:22
// A comment before a primitive type argument is no part of the type the
// message names: it reads 'int', as javac's does.
import java.util.List;

class Commented {
    List</* count */ int> counts;
//~^ J08030 commented-primitive-argument
}
