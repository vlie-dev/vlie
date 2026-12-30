//! tests: J09011 raw-value-to-parameterized-type
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=aba0124d6db1fff6 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@10:30 compiler.warn.prob.found.req(compiler.misc.unchecked.assign,-)@13:16
import java.util.ArrayList;
import java.util.List;

class Lists {
    @SuppressWarnings("rawtypes")
    void run(List raw, ArrayList rawArray) {
        List<String> names = raw;
        //~^ J09011 raw-value-to-parameterized-type
        List<String> more;
        more = rawArray;
        //~^ J09011 raw-value-to-parameterized-type
    }
}
