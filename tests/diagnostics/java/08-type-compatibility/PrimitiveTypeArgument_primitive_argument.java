//! tests: J08030 primitive-argument
//! tests: J08030 primitive-wildcard-bound
//! verdict: javac 27.0.1.1 reject h=68f9147d0491f149 compiler.err.type.found.req(compiler.misc.type.req.ref,-)@7:10 compiler.err.type.found.req(compiler.misc.type.req.ref,-)@10:10
import java.util.List;

class Holders {
    List<int> counts;
//~^ J08030 primitive-argument

    List<? extends long> sizes;
//~^ J08030 primitive-wildcard-bound
}
